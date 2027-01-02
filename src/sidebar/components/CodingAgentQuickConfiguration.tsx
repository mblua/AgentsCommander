import { Component, createEffect, createSignal, For, onCleanup, onMount, Show } from "solid-js";
import type { JSX } from "solid-js";
import type {
  AgentConfig,
  AppSettings,
  CodingAgentDefinition,
  CodingAgentInstallFinished,
  CodingAgentTestedLevel,
  CodingAgentWelcomeStatus,
} from "../../shared/types";
import { CodingAgentsAPI, onCodingAgentInstallFinished, SettingsAPI } from "../../shared/ipc";
import type { UnlistenFn } from "../../shared/transport";
import { settingsStore } from "../../shared/stores/settings";
import { toastStore } from "../../shared/stores/toasts";
import {
  newAgentId,
  definitionToSeed,
  sortWelcomeAgents,
  welcomeVendorForKey
} from "../../shared/agent-presets";
import { codingAgentsStore } from "../stores/coding-agents";
import { language, message } from "../../shared/language";

const CUSTOM_PRESET: CodingAgentDefinition = {
  key: "custom",
  label: "Custom Agent",
  description: "Configure your own Coding Agent",
  color: "#6366f1",
  command: "",
  envs: [],
  isolatedHome: false,
  removable: false,
  updateCommands: [],
  autoUpdate: false,
};

export interface CodingAgentQuickConfigurationProps {
  title: string;
  message: string;
  onClose: () => void;
  onCancel?: () => void;
  onBeforeSave?: (settings: AppSettings) => AppSettings;
  ariaLabel?: string;
  /** Welcome screen only: status and tested chips plus Welcome order. */
  showInstallStatus?: boolean;
  /** Shown first while choosing an agent, and part of the focus trap. */
  languageSetting?: JSX.Element;
}

/** Private detail renderer shared by the catalog error and warning
 *  blocks: the path renders only when present, the reason always. It keeps the
 *  exact elements, order and test ids of the inline markup it replaces and adds
 *  no wrapper element. Props are read reactively, never destructured. */
const DiagnosticDetails: Component<{
  path: string;
  reason: string;
  testIdPrefix: string;
}> = (props) => (
  <>
    <Show when={props.path}>
      <div lang="" data-ac-testid={`${props.testIdPrefix}.path`}>{props.path}</div>
    </Show>
    <div lang="en" data-ac-testid={`${props.testIdPrefix}.reason`}>{props.reason}</div>
  </>
);

/** The modal trap's focusable set. */
const FOCUSABLE_SELECTOR =
  'button:not(:disabled), input:not(:disabled), select:not(:disabled), ' +
  '[tabindex]:not([tabindex="-1"])';

function nextModalTabTarget(
  shiftKey: boolean,
  active: Element | null,
  overlay: HTMLElement,
  first: HTMLElement,
  last: HTMLElement,
): HTMLElement | null {
  // Focus starts on the overlay, outside the list: enter the dialog at either end.
  if (active === overlay) return shiftKey ? last : first;
  if (shiftKey && active === first) return last;
  if (!shiftKey && active === last) return first;
  return null;
}

function trapModalTabKey(
  e: KeyboardEvent,
  modal: HTMLElement,
  overlay: HTMLElement,
): void {
  const focusable = modal.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR);
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  if (!first || !last) return;
  const target = nextModalTabTarget(
    e.shiftKey,
    document.activeElement,
    overlay,
    first,
    last,
  );
  if (!target) return;
  e.preventDefault();
  target.focus();
}

/** The ONLY composer of the install output box text. One trailing line
 *  break per stream is dropped, so real output leaves no blank line before the
 *  exit-code line; everything else, the P3 truncation marker included, is kept. */
export function formatInstallOutput(e: CodingAgentInstallFinished): string {
  const lines = [`$ ${e.command}`];
  if (e.stdout !== "") lines.push(e.stdout.replace(/\r?\n$/, ""));
  if (e.stderr !== "") lines.push(e.stderr.replace(/\r?\n$/, ""));
  lines.push(`exit code: ${e.exitCode ?? "n/a"} (${e.detail})`);
  return lines.join("\n");
}

const CodingAgentQuickConfiguration: Component<CodingAgentQuickConfigurationProps> = (props) => {
  const [selectedPreset, setSelectedPreset] = createSignal<string | null>(null);
  const [selectionGeneration, setSelectionGeneration] = createSignal<number | null>(null);
  const [saving, setSaving] = createSignal(false);
  const [done, setDone] = createSignal(false);
  const [addedLabel, setAddedLabel] = createSignal("");

  const [welcomeStatus, setWelcomeStatus] = createSignal<CodingAgentWelcomeStatus[]>([]);

  const allPresets = () =>
    props.showInstallStatus
      ? [...sortWelcomeAgents(codingAgentsStore.catalog(), welcomeStatus()), CUSTOM_PRESET]
      : [...codingAgentsStore.catalog(), CUSTOM_PRESET];

  // The status rows belong to the catalog generation they were asked
  // in; a response for a superseded generation is discarded. A failure is not
  // fatal: no chips beyond "Not installed" and catalog order. Two reads can be
  // in flight at once, so only the latest request may publish.
  let statusRequest = 0;
  const loadWelcomeStatus = async () => {
    const generation = codingAgentsStore.generation();
    const request = ++statusRequest;
    const isStale = () =>
      generation !== codingAgentsStore.generation() || request !== statusRequest;
    try {
      const rows = await CodingAgentsAPI.welcomeStatus();
      if (isStale()) return;
      publishWelcomeStatus(rows);
    } catch (e) {
      if (isStale()) return;
      console.error("Coding Agent welcome status failed:", e);
      publishWelcomeStatus([]);
    }
  };

  // A publish can unmount (and the re-sort move) the install row holding focus,
  // whichever event started it. Record the focused row's agent, publish, then
  // bring focus back inside the modal: that agent's card, else the trap's first.
  const publishWelcomeStatus = (rows: CodingAgentWelcomeStatus[]) => {
    const focusedRow = document.activeElement?.closest(".onboarding-card-install")
      ? document.activeElement.closest(".onboarding-card-row")
      : null;
    const focusedKey = focusedRow
      ?.querySelector<HTMLElement>('[data-ac-role="agent-preset"]')
      ?.dataset.acAgentKey;
    setWelcomeStatus(rows);
    if (!focusedKey || !modalRef || modalRef.contains(document.activeElement)) return;
    const card = modalRef.querySelector<HTMLElement>(
      `[data-ac-role="agent-preset"][data-ac-agent-key="${focusedKey}"]`
    );
    (card ?? modalRef.querySelector<HTMLElement>(FOCUSABLE_SELECTOR))?.focus();
  };

  const statusRowOf = (key: string) => welcomeStatus().find((row) => row.key === key);
  const statusLabel = (key: string): string => {
    if (key === CUSTOM_PRESET.key) return message("welcome.notNeeded");
    return message(statusRowOf(key)?.installed ? "welcome.installed" : "welcome.notInstalled");
  };
  const statusState = (key: string): string => {
    if (key === CUSTOM_PRESET.key) return "not-needed";
    return statusRowOf(key)?.installed ? "installed" : "missing";
  };
  const testedLevelOf = (key: string): CodingAgentTestedLevel | null => {
    if (key === CUSTOM_PRESET.key) return null;
    return statusRowOf(key)?.testedLevel ?? null;
  };
  /** The chip scopes the level to AgentsCommander BEFORE the level
   *  word, so no level word can read as a judgement of the coding agent itself. */
  const SUPPORT_CHIP = {
    low: "welcome.supportLow",
    medium: "welcome.supportMedium",
    high: "welcome.supportHigh",
  } as const satisfies Record<CodingAgentTestedLevel, string>;
  const supportChipText = (level: CodingAgentTestedLevel): string =>
    message(SUPPORT_CHIP[level]);
  /** Per-level Tested tooltip, verbatim from the issue. */
  const TESTED_TOOLTIP = {
    low: "welcome.supportHelpLow",
    medium: "welcome.supportHelpMedium",
    high: "welcome.supportHelpHigh",
  } as const satisfies Record<CodingAgentTestedLevel, string>;
  const isCustomKey = (key: string) => key === CUSTOM_PRESET.key;
  /** Catalog labels are names and stay as they are; only Custom Agent is translated. */
  const presetLabel = (preset: CodingAgentDefinition): string =>
    isCustomKey(preset.key) ? message("welcome.customAgent") : preset.label;
  /** Welcome identity line: "by <Vendor>", else the raw description (null).
   *  R3: the key-aware lookup, so Grok reads "by SpaceXAI" on an already-seeded install. */
  const vendorLine = (preset: CodingAgentDefinition): string | null => {
    if (isCustomKey(preset.key)) return message("welcome.customDescription");
    const vendor = welcomeVendorForKey(preset.key, preset.description);
    return vendor === null ? null : message("welcome.vendor", { vendor });
  };
  const presetAriaLabel = (preset: CodingAgentDefinition): string => {
    if (!props.showInstallStatus) return `Select ${preset.label}`;
    const level = testedLevelOf(preset.key);
    const names = { agent: presetLabel(preset), status: statusLabel(preset.key) };
    return level
      ? message("welcome.selectAgentSupport", { ...names, support: supportChipText(level) })
      : message("welcome.selectAgent", names);
  };

  // Silent install. Each update publishes a NEW Set so Solid reacts.
  // Install is gated on the install-finished listener being registered, so a
  // fast completion event can never be lost and strand a row in Installing.
  const [installing, setInstalling] = createSignal<Set<string>>(new Set());
  const [installFailed, setInstallFailed] = createSignal<Set<string>>(new Set());
  const [installReady, setInstallReady] = createSignal(false);
  const [installBlocked, setInstallBlocked] = createSignal(false);
  // Per-key failure output and its disclosure; each update publishes a NEW Set or Map.
  const [expandedOutput, setExpandedOutput] = createSignal<Set<string>>(new Set());
  const [installOutput, setInstallOutput] = createSignal<Map<string, string>>(new Map());
  const withKey = (set: Set<string>, key: string) => new Set(set).add(key);
  const withoutKey = (set: Set<string>, key: string) => {
    const next = new Set(set);
    next.delete(key);
    return next;
  };
  const clearOutput = (key: string) => {
    setInstallOutput((map) => {
      const next = new Map(map);
      next.delete(key);
      return next;
    });
    setExpandedOutput((set) => withoutKey(set, key));
  };
  const toggleOutput = (key: string) =>
    setExpandedOutput((set) => (set.has(key) ? withoutKey(set, key) : withKey(set, key)));

  const installCommandOf = (key: string): string | null =>
    statusRowOf(key)?.installCommand ?? null;
  const installEnabled = () => settingsStore.current?.codingAgentInstallEnabled === true;
  const showInstallRow = (key: string): boolean =>
    installEnabled() &&
    !!props.showInstallStatus &&
    !statusRowOf(key)?.installed &&
    installCommandOf(key) !== null &&
    key !== CUSTOM_PRESET.key;

  const copyInstallCommand = async (key: string) => {
    const command = installCommandOf(key);
    if (command === null) return;
    try {
      // The accessor itself throws in a non-secure context.
      await navigator.clipboard.writeText(command);
      toastStore.success(message("welcome.commandCopied"), {
        tag: "coding-agent-install-copy",
        lang: language(),
      });
    } catch (e) {
      console.error("Coding Agent install command copy failed:", e);
    }
  };

  const runInstall = async (key: string) => {
    if (!installEnabled() || !installReady() || installing().has(key)) return;
    setInstallFailed((set) => withoutKey(set, key));
    clearOutput(key);
    setInstalling((set) => withKey(set, key));
    try {
      // Fire-and-forget: the install-finished event ends the run.
      await CodingAgentsAPI.install(key);
    } catch (e) {
      console.error("Coding Agent install failed to start:", e);
      setInstallFailed((set) => withKey(set, key));
      setInstalling((set) => withoutKey(set, key));
    }
  };

  const inCatalog = (key: string) => codingAgentsStore.catalog().some((def) => def.key === key);

  const handleInstallFinished = (payload: CodingAgentInstallFinished) => {
    setInstalling((set) => withoutKey(set, payload.key));
    // An event for an agent the catalog no longer holds stores nothing.
    if (!inCatalog(payload.key)) return;
    if (payload.ok) {
      // The clears unmount the failure block at once; hand focus to the row's
      // Install button first so the status publish still sees a focused row.
      const install = modalRef?.querySelector<HTMLElement>(
        `[data-ac-testid="onboarding.agentPreset.${payload.key}.install"]`
      );
      const block = document.activeElement?.closest(".onboarding-install-failure");
      if (install && block && install.closest(".onboarding-card-install")?.contains(block)) {
        install.focus();
      }
      setInstallFailed((set) => withoutKey(set, payload.key));
      clearOutput(payload.key);
    } else {
      // The expanded flag is left alone: a repeat failure opens collapsed.
      setInstallFailed((set) => withKey(set, payload.key));
      setInstallOutput((map) => new Map(map).set(payload.key, formatInstallOutput(payload)));
    }
    // Presence, not `ok`, turns the row Installed.
    void loadWelcomeStatus();
  };

  const [customLabel, setCustomLabel] = createSignal("");
  const [customCommand, setCustomCommand] = createSignal("");

  // A preset selection belongs to the catalog generation it was made
  // in. A project switch or reload invalidates it: drop the catalog selection
  // and keep the manually typed custom fields.
  let observedGeneration = codingAgentsStore.generation();
  createEffect(() => {
    const current = codingAgentsStore.generation();
    if (current === observedGeneration) return;
    observedGeneration = current;
    setSelectedPreset(null);
    setSelectionGeneration(null);
    if (props.showInstallStatus) void loadWelcomeStatus();
  });

  // Failure state exists only for keys the loaded catalog holds. Prunes only on
  // the loaded false -> true edge: the store empties the catalog before it drops
  // `loaded`, so a mid-refresh run must not prune. A refresh that keeps an agent
  // keeps its failure. `installing` is the install gate and is left alone.
  let observedLoaded = codingAgentsStore.loaded();
  createEffect(() => {
    const current = codingAgentsStore.loaded();
    const settled = current && !observedLoaded;
    observedLoaded = current;
    if (!settled) return;
    setInstallFailed((set) => new Set([...set].filter(inCatalog)));
    setExpandedOutput((set) => new Set([...set].filter(inCatalog)));
    setInstallOutput((map) => new Map([...map].filter(([key]) => inCatalog(key))));
  });

  const isCustom = () => selectedPreset() === "custom";

  /** A catalog preset is current only in the generation that offered it. */
  const isCatalogSelectionCurrent = (): boolean => {
    const key = selectedPreset();
    if (!key || key === "custom") return false;
    if (selectionGeneration() !== codingAgentsStore.generation()) return false;
    return codingAgentsStore.catalog().some((def) => def.key === key);
  };

  const canConfirm = () => {
    if (!selectedPreset()) return false;
    if (isCustom()) return customLabel().trim() !== "" && customCommand().trim() !== "";
    return isCatalogSelectionCurrent();
  };

  const installState = (key: string) => {
    if (installing().has(key)) return "installing";
    if (installBlocked()) return "blocked";
    return installReady() ? "idle" : "pending";
  };

  const confirmState = () => {
    if (saving()) return "saving";
    return canConfirm() ? "ready" : "disabled";
  };

  const handleSelect = (key: string) => {
    if (key === selectedPreset()) {
      setSelectedPreset(null);
      setSelectionGeneration(null);
      return;
    }
    setSelectedPreset(key);
    setSelectionGeneration(codingAgentsStore.generation());
  };

  const handleConfirm = async () => {
    const key = selectedPreset();
    if (!key) return;

    const preset = allPresets().find((p) => p.key === key);
    if (!preset) return;

    // Validate the definition and its generation immediately before
    // starting, then again after the asynchronous settings read below: a preset
    // selected from an old generation must not register after switch/reload.
    const presetGeneration = selectionGeneration();
    if (key !== "custom" && !isCatalogSelectionCurrent()) {
      setSelectedPreset(null);
      setSelectionGeneration(null);
      return;
    }

    setSaving(true);
    try {
      const settings = await SettingsAPI.get();

      if (key !== "custom") {
        const staleSelection =
          presetGeneration !== codingAgentsStore.generation() ||
          !codingAgentsStore.catalog().some((def) => def.key === key);
        if (staleSelection) {
          setSelectedPreset(null);
          setSelectionGeneration(null);
          return;
        }
      }

      let agent: AgentConfig;
      if (key === "custom") {
        agent = {
          id: newAgentId(),
          label: customLabel().trim(),
          command: customCommand().trim(),
          color: preset.color,
          envs: [],
          isolatedHome: false,
        };
      } else {
        const current = codingAgentsStore.catalog().find((def) => def.key === key) ?? preset;
        agent = { id: newAgentId(), ...definitionToSeed(current) };
      }

      const withAgent: AppSettings = {
        ...settings,
        agents: [...settings.agents, agent],
      };
      const updated = props.onBeforeSave ? props.onBeforeSave(withAgent) : withAgent;
      await SettingsAPI.update(updated);
      settingsStore.refresh();

      setAddedLabel(agent.label);
      setDone(true);
    } catch (e) {
      console.error("Coding Agent quick configuration save failed:", e);
    } finally {
      setSaving(false);
    }
  };

  const handleKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      if (done()) {
        props.onClose();
        return;
      }
      props.onCancel?.();
      return;
    }
    if (e.key === "Tab" && modalRef) {
      trapModalTabKey(e, modalRef, overlayRef);
    }
  };

  let overlayRef!: HTMLDivElement;
  let modalRef!: HTMLDivElement;
  onMount(() => {
    overlayRef.focus();
    void codingAgentsStore.ensureLoaded();
    if (props.showInstallStatus) void loadWelcomeStatus();
  });

  // The listen promise may resolve after unmount; the disposed flag
  // makes sure that late unlisten still runs.
  let disposed = false;
  let unlisten: UnlistenFn | null = null;
  onMount(() => {
    if (!props.showInstallStatus) return;
    onCodingAgentInstallFinished(handleInstallFinished)
      .then((fn) => {
        unlisten = fn;
        if (disposed) {
          fn();
          return;
        }
        setInstallReady(true);
      })
      .catch((e) => {
        console.error("Coding Agent install listener registration failed:", e);
        setInstallBlocked(true);
      });
  });
  onCleanup(() => {
    disposed = true;
    unlisten?.();
  });

  return (
    <div
      class="modal-overlay"
      ref={overlayRef}
      onKeyDown={handleKeyDown}
      tabIndex={0}
      data-ac-testid="onboarding.overlay"
      data-ac-role="overlay"
    >
      <div
        class="agent-modal onboarding-modal"
        ref={modalRef}
        role="dialog"
        aria-modal="true"
        aria-label={props.ariaLabel ?? props.title}
        lang={language()}
        data-ac-testid="onboarding.modal"
        data-ac-role="dialog"
        data-ac-state={done() ? "done" : "selecting"}
      >
        <div class="agent-modal-header">
          <span class="agent-modal-title">{props.title}</span>
        </div>

        <div class="wizard-body onboarding-body">
          <Show when={!done()} fallback={
            <div
              class="onboarding-done"
              data-ac-testid="onboarding.done"
              data-ac-role="status"
            >
              <div class="onboarding-done-icon">&#x2713;</div>
              <div class="onboarding-done-text">
                <strong lang="">{addedLabel()}</strong>
                {message("welcome.configured")}
              </div>
              <div class="onboarding-done-hint">{message("welcome.moreLater")}</div>
            </div>
          }>
            {props.languageSetting}
            <p class="onboarding-welcome">{props.message}</p>

            {/* Catalog status: never a silent fallback to embedded
                presets. Paths and reasons render as text. */}
            <Show when={codingAgentsStore.loading()}>
              <div
                class="settings-hint"
                data-ac-testid="onboarding.catalog.loading"
                data-ac-role="status"
              >
                {message("welcome.loadingCatalog")}
              </div>
            </Show>
            <Show when={codingAgentsStore.error()}>
              {(diagnostic) => (
                <div
                  class="settings-hint settings-hint-warning"
                  data-ac-testid="onboarding.catalog.error"
                  data-ac-role="status"
                  data-ac-state={
                    diagnostic().code === "primary-project-changed"
                      ? "source-changed"
                      : "unavailable"
                  }
                >
                  <div>
                    {diagnostic().code === "primary-project-changed"
                      ? message("welcome.sourceChanged")
                      : message("welcome.catalogUnavailable")}
                  </div>
                  <DiagnosticDetails
                    path={diagnostic().path}
                    reason={diagnostic().reason}
                    testIdPrefix="onboarding.catalog.error"
                  />
                </div>
              )}
            </Show>
            <For each={codingAgentsStore.warnings()}>
              {(warning, index) => (
                <div
                  class="settings-hint settings-hint-warning"
                  data-ac-testid={`onboarding.catalog.warning.${index()}`}
                  data-ac-role="status"
                >
                  <DiagnosticDetails
                    path={warning.path}
                    reason={warning.reason}
                    testIdPrefix={`onboarding.catalog.warning.${index()}`}
                  />
                </div>
              )}
            </For>
            <Show
              when={
                codingAgentsStore.error() ||
                codingAgentsStore.warnings().length > 0 ||
                (codingAgentsStore.loaded() && codingAgentsStore.catalog().length === 0)
              }
            >
              <button
                class="new-agent-cancel-btn"
                onClick={() => void codingAgentsStore.refresh()}
                data-ac-testid="onboarding.catalog.reload"
                data-ac-role="button"
              >
                {message("welcome.reloadCatalog")}
              </button>
            </Show>
            <Show
              when={
                codingAgentsStore.loaded() &&
                !codingAgentsStore.error() &&
                codingAgentsStore.catalog().length === 0
              }
            >
              <div
                class="settings-hint"
                data-ac-testid="onboarding.catalog.empty"
                data-ac-role="status"
              >
                {message("welcome.catalogEmpty")}
              </div>
            </Show>

            <div class="onboarding-cards">
              <For each={allPresets()}>
                {(preset) => (
                  <div class="onboarding-card-row">
                    <button
                      class={`onboarding-card ${selectedPreset() === preset.key ? "selected" : ""}`}
                      onClick={() => handleSelect(preset.key)}
                      style={{ "--card-accent": preset.color }}
                      aria-pressed={selectedPreset() === preset.key}
                      aria-label={presetAriaLabel(preset)}
                      data-ac-testid={`onboarding.agentPreset.${preset.key}`}
                      data-ac-role="agent-preset"
                      data-ac-state={selectedPreset() === preset.key ? "selected" : "idle"}
                      data-ac-agent-key={preset.key}
                    >
                      <div
                        class="onboarding-card-icon"
                        style={{ background: preset.color }}
                      >
                        {presetLabel(preset)[0]}
                      </div>
                      <div class="onboarding-card-info">
                        <div
                          class="onboarding-card-name"
                          lang={isCustomKey(preset.key) ? undefined : ""}
                        >
                          {presetLabel(preset)}
                        </div>
                        <Show
                          when={props.showInstallStatus}
                          fallback={<div class="onboarding-card-desc">{preset.description}</div>}
                        >
                          <div
                            class="onboarding-card-vendor"
                            lang={vendorLine(preset) === null ? "" : undefined}
                            data-ac-testid={`onboarding.agentVendor.${preset.key}`}
                          >
                            {vendorLine(preset) ?? preset.description}
                          </div>
                        </Show>
                      </div>
                      <Show when={props.showInstallStatus}>
                        <div class="onboarding-card-chips">
                          <span
                            class="onboarding-chip onboarding-chip-status"
                            data-ac-testid={`onboarding.agentPreset.${preset.key}.status`}
                            data-ac-role="status"
                            data-ac-state={statusState(preset.key)}
                          >
                            {statusLabel(preset.key)}
                          </span>
                          <Show when={testedLevelOf(preset.key)}>
                            {(level) => (
                              <span
                                class="onboarding-chip onboarding-chip-tested"
                                data-ac-testid={`onboarding.agentPreset.${preset.key}.tested`}
                                data-ac-role="status"
                                data-ac-state={level()}
                                title={message(TESTED_TOOLTIP[level()])}
                              >
                                {supportChipText(level())}
                              </span>
                            )}
                          </Show>
                        </div>
                      </Show>
                    </button>
                    <Show when={showInstallRow(preset.key)}>
                      <div class="onboarding-card-install">
                        <code
                          lang=""
                          class="onboarding-install-command"
                          data-ac-testid={`onboarding.agentPreset.${preset.key}.installCommand`}
                        >
                          {installCommandOf(preset.key)}
                        </code>
                        <button
                          class="onboarding-install-copy"
                          type="button"
                          title={message("welcome.copy")}
                          aria-label={message("welcome.copyCommand", { agent: preset.label })}
                          data-ac-testid={`onboarding.agentPreset.${preset.key}.copy`}
                          data-ac-role="button"
                          onClick={() => void copyInstallCommand(preset.key)}
                        >
                          <svg
                            class="onboarding-install-copy-icon"
                            viewBox="0 0 16 16"
                            aria-hidden="true"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1.3"
                          >
                            <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
                            <path d="M10.5 3.5v-.5a1.5 1.5 0 0 0-1.5-1.5H4A1.5 1.5 0 0 0 2.5 3v5A1.5 1.5 0 0 0 4 9.5h.5" />
                          </svg>
                        </button>
                        <button
                          class="onboarding-install-run"
                          type="button"
                          aria-label={message("welcome.installAgent", { agent: preset.label })}
                          aria-disabled={installing().has(preset.key) || !installReady()}
                          data-ac-testid={`onboarding.agentPreset.${preset.key}.install`}
                          data-ac-role="button"
                          data-ac-state={installState(preset.key)}
                          onClick={() => void runInstall(preset.key)}
                        >
                          {message(
                            installing().has(preset.key) ? "welcome.installing" : "welcome.install",
                          )}
                        </button>
                        <Show when={installBlocked()}>
                          <span
                            class="settings-hint settings-hint-warning"
                            data-ac-testid={`onboarding.agentPreset.${preset.key}.installFailed`}
                            data-ac-role="status"
                          >
                            {message("welcome.installUnavailable")}
                          </span>
                        </Show>
                        {/* An event-driven failure has output to disclose; a refused
                            invoke never ran a command, so it has none. */}
                        <Show when={!installBlocked() && installFailed().has(preset.key)}>
                          <div class="onboarding-install-failure">
                            <span
                              class="settings-hint settings-hint-warning"
                              data-ac-testid={`onboarding.agentPreset.${preset.key}.installFailed`}
                              data-ac-role="status"
                            >
                              {message(
                                installOutput().has(preset.key)
                                  ? "welcome.installFailed"
                                  : "welcome.installFailedLog",
                              )}
                            </span>
                            <Show when={installOutput().has(preset.key)}>
                              <button
                                class="onboarding-install-output-toggle"
                                type="button"
                                aria-expanded={expandedOutput().has(preset.key)}
                                aria-label={message(
                                  expandedOutput().has(preset.key)
                                    ? "welcome.hideAgentOutput"
                                    : "welcome.showAgentOutput",
                                  { agent: preset.label },
                                )}
                                data-ac-testid={`onboarding.agentPreset.${preset.key}.outputToggle`}
                                data-ac-role="button"
                                onClick={() => toggleOutput(preset.key)}
                              >
                                {message(
                                  expandedOutput().has(preset.key)
                                    ? "welcome.hideOutput"
                                    : "welcome.showOutput",
                                )}
                              </button>
                              <Show when={expandedOutput().has(preset.key)}>
                                {/* Untrusted process output: a text child, never markup. */}
                                <pre
                                  class="onboarding-install-output"
                                  tabIndex={0}
                                  role="group"
                                  aria-label={message("welcome.agentOutput", {
                                    agent: preset.label,
                                  })}
                                  data-ac-testid={`onboarding.agentPreset.${preset.key}.output`}
                                >
                                  <span lang="">{installOutput().get(preset.key)}</span>
                                </pre>
                              </Show>
                            </Show>
                          </div>
                        </Show>
                      </div>
                    </Show>
                  </div>
                )}
              </For>
            </div>

            <Show when={isCustom()}>
              <div class="onboarding-custom-fields">
                <label class="onboarding-field-label">
                  {message("welcome.agentName")}
                  <input
                    class="onboarding-field-input"
                    type="text"
                    lang={customLabel() ? "" : language()}
                    placeholder={message("welcome.agentPlaceholder")}
                    value={customLabel()}
                    onInput={(e) => setCustomLabel(e.currentTarget.value)}
                    data-ac-testid="onboarding.custom.label"
                    data-ac-role="textbox"
                  />
                </label>
                <label class="onboarding-field-label">
                  {message("welcome.command")}
                  <input
                    class="onboarding-field-input"
                    type="text"
                    lang=""
                    placeholder="my-agent --flag"
                    value={customCommand()}
                    onInput={(e) => setCustomCommand(e.currentTarget.value)}
                    data-ac-testid="onboarding.custom.command"
                    data-ac-role="textbox"
                  />
                </label>
              </div>
            </Show>
          </Show>
        </div>

        <div class="new-agent-footer">
          <Show when={done()} fallback={
            <>
              <Show when={!!props.onCancel}>
                <button
                  class="new-agent-cancel-btn"
                  onClick={() => props.onCancel?.()}
                  data-ac-testid="onboarding.cancel"
                  data-ac-role="button"
                >
                  {message("welcome.cancel")}
                </button>
              </Show>
              <button
                class="new-agent-create-btn"
                disabled={!canConfirm() || saving()}
                onClick={handleConfirm}
                data-ac-testid="onboarding.confirm"
                data-ac-role="button"
                data-ac-state={confirmState()}
              >
                {message(saving() ? "welcome.settingUp" : "welcome.setUp")}
              </button>
            </>
          }>
            <button
              class="new-agent-create-btn"
              onClick={props.onClose}
              data-ac-testid="onboarding.done.close"
              data-ac-role="button"
            >
              {message("welcome.getStarted")}
            </button>
          </Show>
        </div>
      </div>
    </div>
  );
};

export default CodingAgentQuickConfiguration;
