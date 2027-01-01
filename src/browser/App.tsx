import {
  Component,
  createEffect,
  createSignal,
  onCleanup,
  onMount,
  Show,
  type Accessor,
} from "solid-js";
import SidebarApp from "../sidebar/App";
import TerminalApp from "../terminal/App";
import type { UnlistenFn } from "../shared/transport";
import type { MainSidebarSide } from "../shared/types";
import { SettingsAPI, onThemeChanged } from "../shared/ipc";
import {
  railNudgePx,
  registerCompactHost,
  sidebarCompact,
} from "../shared/sidebar-compact";
import MobileApp from "./mobile/MobileApp";
import { createMobileTheme } from "./mobile/mobile-theme";
import { createBrowserViewMode } from "./view-mode";
import "../sidebar/styles/sidebar-all.css";
import "../terminal/styles/terminal.css";
import "./styles/browser.css";

const MIN_SIDEBAR_WIDTH = 200;
const MAX_SIDEBAR_WIDTH = 600;
const DEFAULT_SIDEBAR_SIDE: MainSidebarSide = "right";
const SIDEBAR_ANIMATION_FALLBACK_MS = 400;

interface DesktopBrowserViewProps {
  sidebarSide: Accessor<MainSidebarSide>;
  onToggleSidebarSide: () => void;
  onSwitchToMobile: () => void;
}

const DesktopBrowserView: Component<DesktopBrowserViewProps> = (props) => {
  const [sidebarWidth, setSidebarWidth] = createSignal(300);
  const [dragging, setDragging] = createSignal(false);
  // Epic D22 — host-local on purpose: this host's clamp is [200, 600] while the
  // main host's is [400, 600] and both can mount in one document, so a shared
  // snapshot would restore an out-of-range width into one of them.
  const [browserRestoreWidthPx, setBrowserRestoreWidthPx] = createSignal(0);
  let sidebarPaneRef: HTMLDivElement | undefined;
  let sidebarAnimationTimer: ReturnType<typeof setTimeout> | null = null;
  // Epic D21 — mouse and touch each own their listener pair. The single slot
  // this replaces was unsafe: a later touch start overwrote the mouse
  // teardown, so an ordinary mouseup could no longer remove the mouse pair.
  let endActiveBrowserMouseDrag: (() => void) | null = null;
  let endActiveBrowserTouchDrag: (() => void) | null = null;

  const clampWidth = (raw: number) =>
    Math.max(MIN_SIDEBAR_WIDTH, Math.min(MAX_SIDEBAR_WIDTH, raw));

  const clearSidebarAnimationTimer = (): void => {
    if (sidebarAnimationTimer !== null) {
      clearTimeout(sidebarAnimationTimer);
      sidebarAnimationTimer = null;
    }
  };

  const stopSidebarAnimation = (): void => {
    clearSidebarAnimationTimer();
    sidebarPaneRef?.classList.remove("ac-sidebar-animating");
  };

  // Epic D13 — the transient class carries the only width transition, so a
  // divider drag and the initial render never animate.
  const startSidebarAnimation = (): void => {
    clearSidebarAnimationTimer();
    sidebarPaneRef?.classList.add("ac-sidebar-animating");
    sidebarAnimationTimer = setTimeout(
      stopSidebarAnimation,
      SIDEBAR_ANIMATION_FALLBACK_MS,
    );
  };

  const onSidebarPaneTransitionEnd = (event: TransitionEvent): void => {
    if (event.target !== sidebarPaneRef) {
      return;
    }
    stopSidebarAnimation();
  };

  onCleanup(() => stopSidebarAnimation());

  // Ends both modalities; safe when neither is active.
  const endActiveBrowserDrag = (): void => {
    endActiveBrowserMouseDrag?.();
    endActiveBrowserTouchDrag?.();
  };

  // Epic D21/D22 — the host hook runs pre-flip, so the snapshot and the
  // restore read the mode the user is leaving.
  onCleanup(
    registerCompactHost({
      onBeforeModeChange: (next) => {
        endActiveBrowserDrag();
        if (next) {
          setBrowserRestoreWidthPx(sidebarWidth());
        } else {
          setSidebarWidth(clampWidth(browserRestoreWidthPx()));
        }
        startSidebarAnimation();
      },
    }),
  );
  onCleanup(() => endActiveBrowserDrag());

  const onMouseDown = (e: MouseEvent) => {
    if (sidebarCompact()) return;
    // Same-modality re-entry: retire the pair already listening before this
    // start installs its own, or the first pair survives the next end.
    endActiveBrowserMouseDrag?.();
    e.preventDefault();
    setDragging(true);
    const side = props.sidebarSide();

    const onMouseMove = (moveEvent: MouseEvent) => {
      const raw =
        side === "left" ? moveEvent.clientX : window.innerWidth - moveEvent.clientX;
      setSidebarWidth(clampWidth(raw));
    };

    const onMouseUp = () => {
      endActiveBrowserMouseDrag?.();
    };

    // The mouse owner removes only the mouse pair and leaves any touch owner
    // live. These are mouse events, not pointer events: no capture, no
    // pointerId and no persistWidth here.
    endActiveBrowserMouseDrag = () => {
      document.removeEventListener("mousemove", onMouseMove);
      document.removeEventListener("mouseup", onMouseUp);
      endActiveBrowserMouseDrag = null;
      setDragging(endActiveBrowserTouchDrag !== null);
    };

    document.addEventListener("mousemove", onMouseMove);
    document.addEventListener("mouseup", onMouseUp);
  };

  const onTouchStart = (e: TouchEvent) => {
    if (sidebarCompact()) return;
    // Same-modality re-entry: retire the pair already listening before this
    // start installs its own, or the first pair survives the next end.
    endActiveBrowserTouchDrag?.();
    e.preventDefault();
    setDragging(true);
    const side = props.sidebarSide();

    const onTouchMove = (moveEvent: TouchEvent) => {
      // touchmove always carries at least one active touch.
      const touch = moveEvent.touches[0]!;
      const raw = side === "left" ? touch.clientX : window.innerWidth - touch.clientX;
      setSidebarWidth(clampWidth(raw));
    };

    const onTouchEnd = () => {
      endActiveBrowserTouchDrag?.();
    };

    // Touch is a separate handler from mouse, so it owns its own guard and
    // teardown, and an overlapping mouse drag survives this end.
    endActiveBrowserTouchDrag = () => {
      document.removeEventListener("touchmove", onTouchMove);
      document.removeEventListener("touchend", onTouchEnd);
      endActiveBrowserTouchDrag = null;
      setDragging(endActiveBrowserMouseDrag !== null);
    };

    document.addEventListener("touchmove", onTouchMove);
    document.addEventListener("touchend", onTouchEnd);
  };

  return (
    <div
      class="browser-layout"
      classList={{
        "browser-dragging": dragging(),
        "browser-sidebar-right": props.sidebarSide() === "right",
      }}
    >
      <div
        class="browser-sidebar"
        ref={sidebarPaneRef!}
        style={{
          width: sidebarCompact()
            ? `calc(var(--ac-rail-width) + ${railNudgePx()}px)`
            : `${sidebarWidth()}px`,
        }}
        onTransitionEnd={onSidebarPaneTransitionEnd}
      >
        <SidebarApp embedded railSide={props.sidebarSide()} />
      </div>
      <div
        class="browser-divider"
        onMouseDown={onMouseDown}
        onTouchStart={onTouchStart}
        aria-disabled={sidebarCompact()}
      >
        <div class="browser-divider-handle" />
      </div>
      <div class="browser-terminal">
        {/* The web view has no desktop titlebar to host the Left/Right
            preset, so expose compact view and side controls here. Anchored to
            the terminal pane's top-right corner so they never overlap the
            sidebar's ActionBar. */}
        <div class="browser-top-controls">
          <button
            type="button"
            class="browser-view-toggle"
            title="Switch to mobile view"
            aria-label="Switch to mobile view"
            data-ac-testid="browser.viewToggle"
            onClick={() => props.onSwitchToMobile()}
          >
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
              <rect
                x="4"
                y="1.5"
                width="8"
                height="13"
                rx="1.6"
                fill="none"
                stroke="currentColor"
                stroke-width="1.3"
              />
              <circle cx="8" cy="12" r="0.8" fill="currentColor" />
            </svg>
          </button>
          <button
            type="button"
            class="browser-side-toggle"
            title={
              `Sidebar on the ${props.sidebarSide()} — move it to the ` +
              `${props.sidebarSide() === "right" ? "left" : "right"}`
            }
            aria-label={
              `Move sidebar to the ${props.sidebarSide() === "right" ? "left" : "right"}`
            }
            data-ac-testid="browser.sidebarSideToggle"
            onClick={() => props.onToggleSidebarSide()}
          >
            <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
              <rect
                x="1.5"
                y="2.5"
                width="13"
                height="11"
                rx="2"
                fill="none"
                stroke="currentColor"
                stroke-width="1.3"
              />
              <Show
                when={props.sidebarSide() === "right"}
                fallback={
                  <rect
                    x="2.4"
                    y="3.4"
                    width="4.2"
                    height="9.2"
                    rx="1"
                    fill="currentColor"
                  />
                }
              >
                <rect
                  x="9.4"
                  y="3.4"
                  width="4.2"
                  height="9.2"
                  rx="1"
                  fill="currentColor"
                />
              </Show>
            </svg>
          </button>
        </div>
        <TerminalApp embedded />
      </div>
    </div>
  );
};

const BrowserApp: Component = () => {
  const [sidebarSide, setSidebarSide] = createSignal<MainSidebarSide>(DEFAULT_SIDEBAR_SIDE);
  const { viewMode, setOverride } = createBrowserViewMode();
  const mobileTheme = createMobileTheme();
  // ThemeButton also writes the class, so an app theme that repeats the last value must
  // still be applied again.
  const [appLight, setAppLight] = createSignal(false, { equals: false });
  let disposed = false;
  let unlistenThemeChanged: UnlistenFn | null = null;

  const isLight = () => {
    // Read first: the effect must also run on app theme events while a choice exists.
    const app = appLight();
    return (viewMode() === "mobile" ? mobileTheme.choice() : null) ?? app;
  };

  createEffect(() => {
    document.documentElement.classList.toggle("light-theme", isLight());
  });

  onMount(async () => {
    const unlisten = await onThemeChanged(({ light }) => {
      setAppLight(light);
    });
    if (disposed) {
      unlisten();
      return;
    }
    unlistenThemeChanged = unlisten;

    try {
      const settings = await SettingsAPI.get();
      if (!disposed) {
        setAppLight(settings.themeLight);
        setSidebarSide(
          settings.mainSidebarSide === "left" ? "left" : DEFAULT_SIDEBAR_SIDE,
        );
      }
    } catch (err) {
      console.error("[browser] failed to load settings:", err);
    }
  });

  onCleanup(() => {
    disposed = true;
    unlistenThemeChanged?.();
  });

  const toggleSide = async () => {
    const next: MainSidebarSide = sidebarSide() === "right" ? "left" : "right";
    setSidebarSide(next);
    try {
      const settings = await SettingsAPI.get();
      await SettingsAPI.update({ ...settings, mainSidebarSide: next });
    } catch (err) {
      console.error("[browser] failed to persist sidebar side:", err);
    }
  };

  return (
    <Show
      when={viewMode() === "mobile"}
      fallback={
        <DesktopBrowserView
          sidebarSide={sidebarSide}
          onToggleSidebarSide={() => void toggleSide()}
          onSwitchToMobile={() => setOverride("mobile")}
        />
      }
    >
      <MobileApp
        light={isLight()}
        onToggleTheme={() => mobileTheme.choose(!isLight())}
        onSwitchToDesktop={() => setOverride("desktop")}
      />
    </Show>
  );
};

export default BrowserApp;
