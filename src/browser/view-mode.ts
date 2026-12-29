import { createMemo, createSignal, onCleanup, type Accessor } from "solid-js";

export const MOBILE_BREAKPOINT_PX = 768;

export type BrowserViewMode = "mobile" | "desktop";

export interface BrowserViewModeHandle {
  viewMode: Accessor<BrowserViewMode>;
  setOverride: (mode: BrowserViewMode) => void;
}

/** Parses an explicit `?view=mobile` or `?view=desktop` override from a query string. */
export function parseViewOverride(search: string): BrowserViewMode | null {
  const value = new URLSearchParams(search).get("view");
  if (value === "mobile" || value === "desktop") {
    return value;
  }
  return null;
}

/** Resolves effective browser layout mode: explicit URL override wins over viewport width. */
export function resolveBrowserViewMode(
  search: string,
  viewportWidth: number,
): BrowserViewMode {
  const override = parseViewOverride(search);
  if (override !== null) {
    return override;
  }
  return viewportWidth <= MOBILE_BREAKPOINT_PX ? "mobile" : "desktop";
}

/** Persists `?view=mobile|desktop` via `history.replaceState`, keeping all other params. */
export function applyViewOverrideUrl(mode: BrowserViewMode): void {
  const url = new URL(window.location.href);
  url.searchParams.set("view", mode);
  const next = `${url.pathname}${url.search}${url.hash}`;
  window.history.replaceState(window.history.state, "", next);
}

/** Reactive layout mode combining URL `?view=` override with responsive viewport matching. */
export function createBrowserViewMode(): BrowserViewModeHandle {
  const [override, setOverrideSignal] = createSignal<BrowserViewMode | null>(
    parseViewOverride(window.location.search),
  );

  const hasMatchMedia = typeof window.matchMedia === "function";
  const mql = hasMatchMedia
    ? window.matchMedia(`(max-width: ${MOBILE_BREAKPOINT_PX}px)`)
    : null;

  const [narrow, setNarrow] = createSignal<boolean>(
    mql ? mql.matches : window.innerWidth <= MOBILE_BREAKPOINT_PX,
  );

  if (mql) {
    const onMediaChange = (event: MediaQueryListEvent): void => {
      setNarrow(event.matches);
    };
    if (typeof mql.addEventListener === "function") {
      mql.addEventListener("change", onMediaChange);
      onCleanup(() => mql.removeEventListener("change", onMediaChange));
    } else if (typeof mql.addListener === "function") {
      mql.addListener(onMediaChange);
      onCleanup(() => mql.removeListener(onMediaChange));
    }
  } else {
    const onResize = (): void => {
      setNarrow(window.innerWidth <= MOBILE_BREAKPOINT_PX);
    };
    window.addEventListener("resize", onResize);
    onCleanup(() => window.removeEventListener("resize", onResize));
  }

  const onPopState = (): void => {
    setOverrideSignal(parseViewOverride(window.location.search));
  };
  window.addEventListener("popstate", onPopState);
  onCleanup(() => window.removeEventListener("popstate", onPopState));

  const setOverride = (mode: BrowserViewMode): void => {
    applyViewOverrideUrl(mode);
    setOverrideSignal(mode);
  };

  const viewMode = createMemo<BrowserViewMode>(
    () => override() ?? (narrow() ? "mobile" : "desktop"),
  );

  return { viewMode, setOverride };
}
