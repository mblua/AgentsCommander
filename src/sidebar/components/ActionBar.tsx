import { Component, createSignal, createEffect, onCleanup, Show, onMount } from "solid-js";
import { open } from "@tauri-apps/plugin-dialog";
import { projectStore } from "../stores/project";
import { sessionsStore } from "../stores/sessions";
import type { UnlistenFn } from "../../shared/transport";
import {
  ProjectAPI,
  SettingsAPI,
  SpecBoardAPI,
  emitThemeChanged,
  onOpenSettings
} from "../../shared/ipc";
import { settingsStore } from "../../shared/stores/settings";
import { resourceMonitorStore } from "../../shared/stores/resourceMonitor";
import { setSoundsEnabled } from "../../shared/sound";
import type { ToastKind } from "../../shared/stores/toasts";
import { isBrowser } from "../../shared/platform";
import {
  audioSinkStatus,
  showAudioSinkToast,
  soundButtonLabel,
  soundButtonState,
} from "../audio-sink-warning";
import { sidebarCompact } from "../../shared/sidebar-compact";
import { homeStore } from "../../main/stores/home";
import { centralViewStore } from "../../main/stores/centralView";
import SettingsModal from "./SettingsModal";
import QuestionBoardRow from "./QuestionBoardRow";

const SELECTED_WORKGROUP_VISIBILITY_LABEL = "Always keep selected room visible";

type ResourceBadgeState =
  | "disabled"
  | "unknown"
  | "ok"
  | "warn"
  | "critical"
  | "enforcing"
  | "limit";

type ResourceMonitorView = Pick<typeof resourceMonitorStore, "snapshot" | "error">;

export function computeResourceBadgeState(
  monitorEnabled: boolean | undefined,
  monitor: ResourceMonitorView,
): ResourceBadgeState {
  if (monitorEnabled === false) return "disabled";

  const snapshot = monitor.snapshot;
  if (!snapshot || monitor.error) return "unknown";
  if (snapshot.overallState === "critical" || snapshot.overallState === "enforcing") {
    return snapshot.overallState;
  }
  if (snapshot.overallState === "warn") return "warn";
  if (
    snapshot.maxConcurrentAgentGroups > 0 &&
    snapshot.activeAgentGroups >= snapshot.maxConcurrentAgentGroups
  ) {
    return "limit";
  }
  if (snapshot.overallState === "unknown") {
    return "unknown";
  }
  return "ok";
}

/** `on` stays a thunk so it is read (and tracked) only when not disabled. */
export function triState(
  disabled: boolean,
  on: () => boolean,
  labels: [disabled: string, on: string, off: string],
): string {
  if (disabled) return labels[0];
  return on() ? labels[1] : labels[2];
}

export function activeClass(flag: boolean): string {
  return flag ? "active" : "";
}

const ActionBar: Component = () => {
  const [showDropdown, setShowDropdown] = createSignal(false);
  const [showSettings, setShowSettings] = createSignal(false);
  const [pendingSection, setPendingSection] = createSignal<string | undefined>(
    undefined,
    { equals: false }
  );
  const [confirmPath, setConfirmPath] = createSignal<string | null>(null);
  const [toastMsg, setToastMsg] = createSignal<{ message: string; kind: ToastKind } | null>(null);
  const [isPendingDialog, setIsPendingDialog] = createSignal(false);
  const [showBrowserCreateProjectNotice, setShowBrowserCreateProjectNotice] = createSignal(false);
  const [localThemeLight, setLocalThemeLight] = createSignal(
    settingsStore.current?.themeLight ?? false,
  );
  createEffect(() => {
    const t = settingsStore.current?.themeLight;
    if (t !== undefined) setLocalThemeLight(t);
  });
  const isLight = (): boolean => localThemeLight();
  let dropdownRef: HTMLDivElement | undefined;

  const onClickAway = (e: MouseEvent) => {
    if (dropdownRef && !dropdownRef.contains(e.target as Node)) {
      setShowDropdown(false);
    }
  };

  createEffect(() => {
    if (showDropdown()) {
      document.addEventListener("mousedown", onClickAway);
    } else {
      document.removeEventListener("mousedown", onClickAway);
    }
  });

  onCleanup(() => document.removeEventListener("mousedown", onClickAway));

  const onConfirmKeyDown = (e: KeyboardEvent) => {
    if (e.key === "Escape") setConfirmPath(null);
  };

  createEffect(() => {
    if (confirmPath()) {
      window.addEventListener("keydown", onConfirmKeyDown);
    } else {
      window.removeEventListener("keydown", onConfirmKeyDown);
    }
  });

  onCleanup(() => window.removeEventListener("keydown", onConfirmKeyDown));

  let disposed = false;
  let unlistenOpenSettings: UnlistenFn | null = null;
  let stopResourcePolling: (() => void) | null = null;
  onMount(async () => {
    const unlisten = await onOpenSettings((section) => {
      setPendingSection(section);
      setShowSettings(true);
    });
    if (disposed) {
      unlisten();
      return;
    }
    unlistenOpenSettings = unlisten;
    stopResourcePolling = resourceMonitorStore.startPolling({
      activeIntervalMs: 10_000,
      idleIntervalMs: 15_000,
      backoffIntervalMs: 20_000,
      backoffWhenIdle: settingsStore.current?.resourceBackoffPolling ?? true,
      keepLastSnapshot: settingsStore.current?.resourceKeepLastSnapshot ?? true,
    });
  });
  onCleanup(() => {
    disposed = true;
    if (unlistenOpenSettings) unlistenOpenSettings();
    if (stopResourcePolling) stopResourcePolling();
  });

  const handleNewProject = async () => {
    if (isBrowser) {
      setShowDropdown(false);
      setShowBrowserCreateProjectNotice(true);
      return;
    }
    if (isPendingDialog()) return;
    setShowDropdown(false);
    setIsPendingDialog(true);
    try {
      const { picked, hasWorkspace, loadError } = await projectStore.pickAndCheck();
      if (!picked) return;
      if (loadError) showToast(loadError, "error");
      if (!hasWorkspace) {
        try {
          await projectStore.createAndLoad(picked);
        } catch (e) {
          showToast(typeof e === "string" ? e : String(e), "error");
        }
      }
    } finally {
      setIsPendingDialog(false);
    }
  };

  const showToast = (msg: string, kind: ToastKind) => {
    setToastMsg({ message: msg, kind });
    setTimeout(() => setToastMsg(null), 3000);
  };

  const handleOpenProject = async () => {
    if (isPendingDialog()) return;
    setShowDropdown(false);
    setIsPendingDialog(true);
    try {
      const picked = await open({ directory: true, title: "Select AC Project Folder" });
      if (!picked) return;
      const hasWorkspace = await ProjectAPI.checkPath(picked);
      if (hasWorkspace) {
        const loadError = await projectStore.loadProject(picked);
        if (loadError) showToast(loadError, "error");
      } else {
        showToast("No AC project found in this folder (.ac/ not found)", "warning");
      }
    } finally {
      setIsPendingDialog(false);
    }
  };

  const handleConfirmCreate = async () => {
    const path = confirmPath();
    if (path) {
      await projectStore.createAndLoad(path);
      setConfirmPath(null);
    }
  };

  const isSoundsEnabled = (): boolean =>
    settingsStore.current?.soundsEnabled ?? true;
  const soundState = () =>
    soundButtonState(!!settingsStore.current, isSoundsEnabled(), audioSinkStatus());
  const handleToggleMute = async () => {
    if (soundState() === "alert") showAudioSinkToast();
    const previousValue = isSoundsEnabled();
    const newValue = !previousValue;
    setSoundsEnabled(newValue);
    try {
      await SettingsAPI.setSoundsEnabled(newValue);
      settingsStore.refresh();
    } catch (err) {
      setSoundsEnabled(previousValue);
      const msg = err instanceof Error ? err.message : String(err);
      showToast(`Failed to ${newValue ? "unmute" : "mute"} sounds: ${msg}`, "error");
    }
  };

  const applyThemeClass = (light: boolean) => {
    document.documentElement.classList.toggle("light-theme", light);
  };
  const handleToggleTheme = async () => {
    const previousValue = isLight();
    const newValue = !previousValue;
    setLocalThemeLight(newValue);
    applyThemeClass(newValue);
    emitThemeChanged(newValue).catch(console.error);
    try {
      await SettingsAPI.setThemeLight(newValue);
      settingsStore.refresh();
    } catch (err) {
      setLocalThemeLight(previousValue);
      applyThemeClass(previousValue);
      emitThemeChanged(previousValue).catch(console.error);
      const msg = err instanceof Error ? err.message : String(err);
      showToast(`Failed to switch to ${newValue ? "light" : "dark"} theme: ${msg}`, "error");
    }
  };

  const resourceBadgeState = (): ResourceBadgeState =>
    computeResourceBadgeState(settingsStore.current?.resourceMonitorEnabled, resourceMonitorStore);

  const resourceBadgeTitle = (): string => {
    const state = resourceBadgeState();
    const snapshot = resourceMonitorStore.snapshot;
    if (state === "disabled") return "Resource Monitor disabled";
    if (!snapshot) return "Resource Monitor status unknown";
    return `Resource Monitor: ${snapshot.activeAgentGroups}/${
      snapshot.maxConcurrentAgentGroups
    } agents, ${state}`;
  };

  const handleToggleResourceMonitor = () => {
    centralViewStore.toggleResourceMonitor();
  };

  const homeLabel = () => (homeStore.visible ? "Hide Home" : "Show Home");
  const browserLabel = () => (centralViewStore.isBrowser ? "Hide web browser" : "Show web browser");
  const soundsLabel = () => soundButtonLabel(soundState());
  return (
    <>
      <div
        class="action-bar"
        data-ac-testid="actionBar"
        data-ac-role="surface"
      >
        <Show when={!sidebarCompact()}>
        <div class="action-bar-dropdown" ref={dropdownRef}>
          <button
            class="action-bar-dropdown-btn"
            disabled={isPendingDialog()}
            onClick={() => setShowDropdown(!showDropdown())}
            aria-expanded={showDropdown()}
            data-ac-testid="actionBar.newOpen"
            data-ac-role="button"
            data-ac-state={triState(
              isPendingDialog(),
              () => showDropdown(),
              ["disabled", "open", "closed"]
            )}
          >
            New / Open
            <svg aria-hidden="true" class="action-bar-chevron"
              width="10" height="6" viewBox="0 0 10 6" fill="none">
              <path
                d="M1 1l4 4 4-4"
                stroke="currentColor"
                stroke-width="1.5"
                stroke-linecap="round"
                stroke-linejoin="round"
              />
            </svg>
          </button>
          <Show when={showDropdown()}>
            <div
              class="action-bar-menu"
              data-ac-testid="actionBar.menu"
              data-ac-role="menu"
            >
              <button
                class="action-bar-menu-item"
                disabled={isPendingDialog()}
                onClick={handleNewProject}
                data-ac-testid="actionBar.menu.newProject"
                data-ac-role="menuitem"
                data-ac-state={isPendingDialog() ? "disabled" : "ready"}
              >
                &#x1F4C1; New Project
              </button>
              <button
                class="action-bar-menu-item"
                disabled={isPendingDialog()}
                onClick={handleOpenProject}
                data-ac-testid="actionBar.menu.openProject"
                data-ac-role="menuitem"
                data-ac-state={isPendingDialog() ? "disabled" : "ready"}
              >
                &#x1F4C2; Open Project
              </button>
            </div>
          </Show>
        </div>
        </Show>
        <div class="action-bar-icons">
          <Show when={!sidebarCompact()}>
          <Show when={settingsStore.current?.specBoardEnabled === true}>
            <button
              class="toolbar-gear-btn"
              onClick={() => SpecBoardAPI.open()}
              title="Spec board"
              data-ac-testid="actionBar.specBoard"
              data-ac-role="button"
            >
              &#x25A7;
            </button>
          </Show>

          <button
            class={`toolbar-gear-btn ${activeClass(homeStore.visible)}`}
            onClick={() => homeStore.toggle()}
            title={homeLabel()}
            aria-label={homeLabel()}
            aria-pressed={homeStore.visible}
            data-ac-testid="actionBar.home"
            data-ac-role="button"
            data-ac-state={homeStore.visible ? "visible" : "hidden"}
          >
            &#x1F3E0;
          </button>
          {/* Native window over the pane; desktop app only. */}
          <Show when={!isBrowser}>
          {/* Opt-in via webBrowserEnabled in settings.json; off by default. */}
          <Show when={settingsStore.current?.webBrowserEnabled === true}>
            <button
              class={`toolbar-gear-btn web-browser-toggle-btn ${activeClass(
                centralViewStore.isBrowser
              )}`}
              onClick={() => centralViewStore.toggleBrowser()}
              title={browserLabel()}
              aria-label={browserLabel()}
              aria-pressed={centralViewStore.isBrowser}
              data-ac-testid="actionBar.webBrowser"
              data-ac-role="button"
              data-ac-state={centralViewStore.isBrowser ? "visible" : "hidden"}
            >
              WWW
            </button>
          </Show>
            {/* Context history in the central pane; desktop app only. */}
            {/* Only while recording is on; hiding never closes an open pane. */}
            <Show when={settingsStore.current?.contextHistoryEnabled === true}>
              <button
                class={`toolbar-gear-btn ${activeClass(centralViewStore.isContextHistory)}`}
                onClick={() => centralViewStore.toggleContextHistory()}
                title="Context history"
                aria-label="Context history"
                aria-pressed={centralViewStore.isContextHistory}
                data-ac-testid="actionBar.contextHistory"
                data-ac-role="button"
                data-ac-state={centralViewStore.isContextHistory ? "visible" : "hidden"}
              >
                CTX
              </button>
            </Show>
          </Show>
          <button
            class={`toolbar-gear-btn coord-sort-activity-btn ${activeClass(
              sessionsStore.coordSortByActivity
            )}`}
            disabled={!sessionsStore.hydrated || sessionsStore.toggleInFlight}
            onClick={() => sessionsStore.toggleCoordSortByActivity()}
            title={
              sessionsStore.coordSortByActivity
                ? "Show recent orchestrators first"
                : "Show orchestrators in default order"
            }
            aria-pressed={sessionsStore.coordSortByActivity}
            data-ac-testid="actionBar.sortCoordinators"
            data-ac-role="button"
            data-ac-state={triState(
              !sessionsStore.hydrated || sessionsStore.toggleInFlight,
              () => sessionsStore.coordSortByActivity,
              ["disabled", "recent", "default"],
            )}
          >
            &#x1F525;
          </button>
          <button
            class={`toolbar-gear-btn ${activeClass(!isSoundsEnabled())}`}
            disabled={!settingsStore.current}
            onClick={handleToggleMute}
            title={soundsLabel()}
            aria-label={soundsLabel()}
            aria-pressed={!isSoundsEnabled()}
            data-ac-testid="actionBar.sounds"
            data-ac-role="button"
            data-ac-state={soundState()}
          >
            {isSoundsEnabled() ? "🔊" : "🔇"}
          </button>
          <button
            class={`toolbar-gear-btn show-categories-btn ${activeClass(
              sessionsStore.showCategories
            )}`}
            onClick={() => sessionsStore.toggleShowCategories()}
            title={
              sessionsStore.showCategories
                ? "Hide category sections"
                : "Show category sections"
            }
            aria-pressed={sessionsStore.showCategories}
            data-ac-testid="actionBar.categories"
            data-ac-role="button"
            data-ac-state={sessionsStore.showCategories ? "visible" : "hidden"}
          >
            &#x1F441;
          </button>
          <button
            class={`toolbar-gear-btn show-categories-btn ${activeClass(
              sessionsStore.alwaysShowSelectedWorkgroup
            )}`}
            onClick={() => sessionsStore.toggleAlwaysShowSelectedWorkgroup()}
            title={SELECTED_WORKGROUP_VISIBILITY_LABEL}
            aria-label={SELECTED_WORKGROUP_VISIBILITY_LABEL}
            aria-pressed={sessionsStore.alwaysShowSelectedWorkgroup}
            data-ac-testid="actionBar.pinSelectedWorkgroup"
            data-ac-role="button"
            data-ac-state={sessionsStore.alwaysShowSelectedWorkgroup ? "pinned" : "default"}
          >
            &#x1F4CC;
          </button>
          <button
            class={`toolbar-gear-btn resource-monitor-btn state-${
              resourceBadgeState()
            } ${activeClass(
              centralViewStore.isResourceMonitor
            )}`}
            onClick={handleToggleResourceMonitor}
            title={resourceBadgeTitle()}
            aria-label={resourceBadgeTitle()}
            aria-pressed={centralViewStore.isResourceMonitor}
            data-ac-testid="actionBar.resourceMonitor"
            data-ac-role="button"
            data-ac-state={resourceBadgeState()}
          >
            <span class="resource-monitor-glyph" aria-hidden="true">&#x25A6;</span>
          </button>
          </Show>
          <button
            class="toolbar-gear-btn"
            disabled={!settingsStore.current}
            onClick={handleToggleTheme}
            title="Toggle theme"
            data-ac-testid="actionBar.theme"
            data-ac-role="button"
            data-ac-state={triState(
              !settingsStore.current,
              () => isLight(),
              ["disabled", "light", "dark"]
            )}
          >
            {isLight() ? "\u2600\uFE0F" : "\uD83C\uDF19"}
          </button>
          <button
            class="toolbar-gear-btn"
            onClick={() => { setPendingSection(undefined); setShowSettings(true); }}
            title="Settings"
            data-ac-testid="actionBar.settings"
            data-ac-role="button"
          >
            &#x2699;
          </button>
        </div>
      </div>

      {showSettings() && (
        <SettingsModal
          onClose={() => setShowSettings(false)}
          section={pendingSection()}
        />
      )}
      <Show when={showBrowserCreateProjectNotice()}>
        <div
          class="modal-overlay"
          role="none"
          onClick={(e) => {
            if (e.target !== e.currentTarget) e.stopPropagation();
          }}
          data-ac-testid="project.browserCreateNotice.overlay"
          data-ac-role="overlay"
        >
          <div
            class="agent-modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="projectBrowserCreateNoticeTitle"
            style={{ "max-width": "380px" }}
            data-ac-testid="project.browserCreateNotice.dialog"
            data-ac-role="dialog"
          >
            <div class="agent-modal-header">
              <span id="projectBrowserCreateNoticeTitle" class="agent-modal-title">
                Create a project from the desktop app
              </span>
            </div>
            <div class="new-agent-form">
              <p style={{ margin: "0", "line-height": "1.5", opacity: 0.85 }}>
                Creating a new project isn't available in the browser view. Open the
                AgentsCommander desktop app to create a project — it will then appear here.
              </p>
              <div class="new-agent-footer">
                <button
                  class="new-agent-create-btn"
                  onClick={() => setShowBrowserCreateProjectNotice(false)}
                  data-ac-testid="project.browserCreateNotice.dismiss"
                  data-ac-role="button"
                >
                  Got it
                </button>
              </div>
            </div>
          </div>
        </div>
      </Show>
      <Show when={confirmPath()}>
        <div
          class="confirm-overlay"
          role="none"
          onClick={(e) => {
            if (e.target !== e.currentTarget) e.stopPropagation();
          }}
          data-ac-testid="project.createConfirm.overlay"
          data-ac-role="overlay"
        >
          <div
            class="confirm-dialog"
            role="dialog"
            aria-modal="true"
            data-ac-testid="project.createConfirm.dialog"
            data-ac-role="dialog"
          >
            <p class="confirm-text">
              This folder does not have an AC project. Do you want to create a new project here?
            </p>
            <p class="confirm-path">{confirmPath()}</p>
            <div class="confirm-actions">
              <button
                class="confirm-btn confirm-btn-yes"
                onClick={handleConfirmCreate}
                data-ac-testid="project.createConfirm.confirm"
                data-ac-role="button"
              >
                Yes, create project
              </button>
              <button
                class="confirm-btn confirm-btn-no"
                onClick={() => setConfirmPath(null)}
                data-ac-testid="project.createConfirm.cancel"
                data-ac-role="button"
              >
                Cancel
              </button>
            </div>
          </div>
        </div>
      </Show>
      <Show when={toastMsg()?.message}>
        <div class={`toast-${toastMsg()?.kind}`}>{toastMsg()?.message}</div>
      </Show>
      <QuestionBoardRow />
    </>
  );
};

export default ActionBar;
