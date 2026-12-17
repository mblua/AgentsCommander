import { noteMainWindow } from "../../shared/main-window-diagnostics";
import { Component, Show, For, createSignal, createMemo, onMount, onCleanup } from "solid-js";
import iconUrl from "../../assets/icon-16.png";
import {
  InstanceAPI,
  ScreenshotAPI,
  SettingsAPI,
  onScreenshotHotkeyStatusChanged,
} from "../../shared/ipc";
import { isTauri } from "../../shared/platform";
import { sidebarCompact } from "../../shared/sidebar-compact";
import { extractWorkgroupName, computeTrailingText } from "../../shared/path-extractors";
import { terminalStore } from "../../terminal/stores/terminal";
import type { MainSidebarSide } from "../../shared/types";
import ThemeButton from "./ThemeButton";
import WebServerMenu from "./WebServerMenu";
import ZoomStepper from "./ZoomStepper";
import {
  DEFAULT_MAIN_SIDEBAR_WIDTH,
  MAIN_SIDEBAR_MAX_WIDTH,
  MAIN_SIDEBAR_MIN_WIDTH,
} from "../../shared/sidebar-layout";

declare const __APP_VERSION__: string;
const APP_VERSION = __APP_VERSION__;

const SIDEBAR_WIDTH_PRESETS: Array<{ label: string; width: number }> = [
  { label: "Narrow", width: MAIN_SIDEBAR_MIN_WIDTH },
  { label: "Default", width: DEFAULT_MAIN_SIDEBAR_WIDTH },
  { label: "Wide", width: MAIN_SIDEBAR_MAX_WIDTH },
];

const SIDEBAR_SIDE_PRESETS: Array<{ label: string; side: MainSidebarSide }> = [
  { label: "Left", side: "left" },
  { label: "Right", side: "right" },
];

const formatScreenshotHotkeyForDisplay = (canonicalHotkey: string): string | null => {
  const displayTokens = canonicalHotkey.split("+").map((token) => token.trim());
  if (displayTokens.some((token) => token.length === 0)) return null;

  return displayTokens.join(" + ");
};

// The hotkey to show in the chip: the configured combo only when the backend
// reports it registered without error and it formats cleanly; otherwise null.
const activeHotkey = (status: unknown): string | null => {
  if (typeof status !== "object" || status === null) return null;
  const s = status as { registered?: unknown; error?: unknown; configured?: unknown };
  return s.registered === true &&
    s.error === null &&
    typeof s.configured === "string" &&
    formatScreenshotHotkeyForDisplay(s.configured) !== null
    ? s.configured
    : null;
};

// The camera chip is always visible in the native app and a click
// starts a capture; the key appears only when the backend reports the hotkey
// active (startup read below, then `screenshot_hotkey_status_changed`).
// The backend now registers the hotkey at the top of setup, so the
// first read almost always lands after registration. This bounded re-read is
// the hardening that keeps a slow boot from showing no key for the rest of
// the session; the ceiling exists so a permanently undecided runtime cannot
// poll forever.
const HOTKEY_STATUS_RETRY_DELAY_MS = 250;
const HOTKEY_STATUS_MAX_RETRIES = 20;

const ScreenshotHotkeyStatusChip: Component = () => {
  const [canonicalHotkey, setCanonicalHotkey] = createSignal<string | null>(null);
  const displayHotkey = createMemo(() => {
    const canonical = canonicalHotkey();
    return canonical === null ? null : formatScreenshotHotkeyForDisplay(canonical);
  });

  onMount(() => {
    let disposed = false;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;

    onCleanup(() => {
      disposed = true;
      if (retryTimer !== null) clearTimeout(retryTimer);
    });

    const attempt = (remaining: number) => {
      void ScreenshotAPI.getHotkeyStatus()
        .catch(() => null)
        .then((status) => {
          if (disposed) return;
          if (status !== null && status.registered === true) {
            // Registration is decided; later changes arrive as status events.
            setCanonicalHotkey(activeHotkey(status));
            return;
          }
          // `registered: false` with `error: null` is the pre-registration
          // default, the only genuinely transient state. A non-null error is a
          // decided refusal and must never be retried.
          if ((status?.error ?? null) === null && remaining > 0) {
            retryTimer = setTimeout(
              () => attempt(remaining - 1),
              HOTKEY_STATUS_RETRY_DELAY_MS,
            );
          }
        });
    };

    attempt(HOTKEY_STATUS_MAX_RETRIES);

    let unlistenStatus: (() => void) | null = null;
    onCleanup(() => unlistenStatus?.());
    onScreenshotHotkeyStatusChanged((s) => {
      if (!disposed) setCanonicalHotkey(activeHotkey(s));
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else unlistenStatus = unlisten;
      })
      .catch((err) => console.warn("[screenshot] status subscribe failed:", err));
  });

  const label = () =>
    displayHotkey() ? `Take a screenshot (${displayHotkey()})` : "Take a screenshot";

  return (
    <button
      type="button"
      class="screenshot-hotkey-status"
      data-ac-testid="screenshot-hotkey-status"
      title={label()}
      aria-label={label()}
      onClick={() =>
        void ScreenshotAPI.startCapture().catch((err) =>
          console.error("[screenshot] startCapture failed:", err))}
    >
      <span class="screenshot-hotkey-status-icon" aria-hidden="true">&#x1F4F7;</span>
      <Show when={displayHotkey()}>
        {(hotkey) => <span class="screenshot-hotkey-status-text">{hotkey()}</span>}
      </Show>
    </button>
  );
};

const Titlebar: Component = () => {
  const [themeError, setThemeError] = createSignal<{ message: string }>();
  let themeErrorTimer: ReturnType<typeof setTimeout> | undefined;
  let disposed = false;

  const showThemeError = (message: string) => {
    if (disposed) return;
    clearTimeout(themeErrorTimer);
    setThemeError({ message });
    themeErrorTimer = setTimeout(() => setThemeError(undefined), 3000);
  };

  onCleanup(() => {
    disposed = true;
    clearTimeout(themeErrorTimer);
  });

  const [layoutOpen, setLayoutOpen] = createSignal(false);
  const [webServerOpen, setWebServerOpen] = createSignal(false);
  const [instanceLabel, setInstanceLabel] = createSignal("");
  const [currentSide, setCurrentSide] = createSignal<MainSidebarSide>("right");
  const wgName = createMemo(() => extractWorkgroupName(terminalStore.activeWorkingDirectory));
  const trailingText = createMemo(() =>
    computeTrailingText(terminalStore.activeWorkingDirectory, terminalStore.activeSessionName),
  );

  const setLayoutMenuOpen = (nextOpen: boolean) => {
    setLayoutOpen(nextOpen);
    if (nextOpen) setWebServerOpen(false);
  };

  const setWebServerMenuOpen = (nextOpen: boolean) => {
    setWebServerOpen(nextOpen);
    if (nextOpen) setLayoutOpen(false);
  };

  const handleMinimize = async () => {
    if (!isTauri) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const win = getCurrentWindow();
    noteMainWindow(win.label, { caller: "Titlebar", action: "minimize" });
    win.minimize();
  };
  const handleMaximize = async () => {
    if (!isTauri) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const win = getCurrentWindow();
    if (await win.isMaximized()) {
      noteMainWindow(win.label, { caller: "Titlebar", action: "unmaximize" });
      win.unmaximize();
    } else {
      noteMainWindow(win.label, { caller: "Titlebar", action: "maximize" });
      win.maximize();
    }
  };
  const handleClose = async () => {
    if (!isTauri) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    const win = getCurrentWindow();
    noteMainWindow(win.label, { caller: "Titlebar", action: "close" });
    win.close();
  };

  const applyWidthPreset = async (width: number) => {
    setLayoutMenuOpen(false);
    if (sidebarCompact()) return;          // epic D12: no event, no persist, while compact
    window.dispatchEvent(new CustomEvent("main-sidebar-width-change", { detail: { width } }));
    try {
      const settings = await SettingsAPI.get();
      await SettingsAPI.update({ ...settings, mainSidebarWidth: width });
    } catch (err) {
      console.error("applyWidthPreset failed:", err);
    }
  };

  const applySidePreset = async (side: MainSidebarSide) => {
    setLayoutMenuOpen(false);
    setCurrentSide(side);
    window.dispatchEvent(new CustomEvent("main-sidebar-side-change", { detail: { side } }));
    try {
      const settings = await SettingsAPI.get();
      await SettingsAPI.update({ ...settings, mainSidebarSide: side });
    } catch (err) {
      console.error("applySidePreset failed:", err);
    }
  };

  const handleClickOutside = (e: MouseEvent) => {
    const target = e.target as HTMLElement;
    if (layoutOpen() && !target.closest(".layout-dropdown-wrapper")) {
      setLayoutOpen(false);
    }
    if (webServerOpen() && !target.closest(".webserver-menu-wrapper")) {
      setWebServerOpen(false);
    }
  };

  onMount(async () => {
    document.addEventListener("click", handleClickOutside);
    onCleanup(() => document.removeEventListener("click", handleClickOutside));
    try {
      const settings = await SettingsAPI.get();
      setCurrentSide(settings.mainSidebarSide === "left" ? "left" : "right");
    } catch { /* keep default */ }
    if (isTauri) {
      try {
        const label = await InstanceAPI.getLabel();
        if (label) setInstanceLabel(label);
      } catch { /* non-Tauri or command unavailable */ }
    }
  });

  const titlebar = (
    <div class="titlebar" data-tauri-drag-region>
      <div class="titlebar-brand" data-tauri-drag-region>
        <img src={iconUrl} class="titlebar-icon" alt="" draggable={false} />
        <span class="titlebar-title" data-tauri-drag-region>
          agents commander
        </span>
        <span class="titlebar-version" data-tauri-drag-region>
          v{APP_VERSION}
        </span>
        {import.meta.env.DEV && (
          <span class="titlebar-dev-badge" data-tauri-drag-region>DEV</span>
        )}
        {instanceLabel() && (
          <span class="titlebar-stage-badge" data-tauri-drag-region>{instanceLabel()}</span>
        )}
        <Show when={wgName()}>
          <span class="titlebar-wg-badge" data-tauri-drag-region>{wgName()}</span>
        </Show>
        <Show when={trailingText()} fallback={<span class="titlebar-session-name">Terminal</span>}>
          <span class="titlebar-session-name">{trailingText()}</span>
        </Show>
      </div>
      <div class="titlebar-controls">
        <Show when={isTauri}>
          <>
            <ThemeButton class="titlebar-btn" onError={showThemeError} />
            <ScreenshotHotkeyStatusChip />
            <WebServerMenu
              open={webServerOpen()}
              onOpenChange={setWebServerMenuOpen}
            />
          </>
        </Show>
        <ZoomStepper />
        <div class="layout-dropdown-wrapper">
          <button
            class={`titlebar-btn titlebar-btn-layout ${layoutOpen() ? "open" : ""}`}
            onClick={(e) => { e.stopPropagation(); setLayoutMenuOpen(!layoutOpen()); }}
            title="Sidebar layout"
            data-ac-testid="titlebar.layout.button"
          >
            &#x2637;
          </button>
          {layoutOpen() && (
            <div class="layout-dropdown" data-ac-testid="titlebar.layout.menu">
              <div class="layout-section-label">Side</div>
              <fieldset
                class="layout-segmented"
                aria-label="Sidebar side"
                style={{ border: "0", margin: "0", "min-width": "0" }}
              >
                <For each={SIDEBAR_SIDE_PRESETS}>
                  {(preset) => (
                    <button
                      class={`layout-segment ${currentSide() === preset.side ? "active" : ""}`}
                      onClick={() => applySidePreset(preset.side)}
                      aria-pressed={currentSide() === preset.side}
                      data-ac-testid={`titlebar.layout.side.${preset.side}`}
                    >
                      {preset.label}
                    </button>
                  )}
                </For>
              </fieldset>
              <div class="layout-section-label">Width</div>
              <For each={SIDEBAR_WIDTH_PRESETS}>
                {(preset) => (
                  <button
                    class="layout-option"
                    disabled={sidebarCompact()}
                    onClick={() => applyWidthPreset(preset.width)}
                  >
                    <span class="layout-option-icon">&#x2630;</span>
                    {preset.label} — {preset.width}px
                  </button>
                )}
              </For>
            </div>
          )}
        </div>
        <Show when={isTauri}>
          <button class="titlebar-btn" onClick={handleMinimize} title="Minimize">
            &#x2014;
          </button>
          <button class="titlebar-btn" onClick={handleMaximize} title="Maximize">
            &#x25A1;
          </button>
          <button
            class="titlebar-btn titlebar-btn-close"
            data-ac-testid="titlebar.close"
            onClick={handleClose}
            title="Close"
          >
            &#x2715;
          </button>
        </Show>
      </div>
    </div>
  );

  return (
    <>
      {titlebar}
      <Show when={themeError()} keyed>
        {(error) => <div class="toast-error">{error.message}</div>}
      </Show>
    </>
  );
};

export default Titlebar;
