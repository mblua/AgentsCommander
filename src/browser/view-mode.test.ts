// @vitest-environment jsdom
import { createRoot } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  applyViewOverrideUrl,
  createBrowserViewMode,
  MOBILE_BREAKPOINT_PX,
  parseViewOverride,
  resolveBrowserViewMode,
} from "./view-mode";

const INITIAL_WIDTH = window.innerWidth;
const INITIAL_MATCH_MEDIA = window.matchMedia;

function setViewportWidth(width: number): void {
  Object.defineProperty(window, "innerWidth", {
    configurable: true,
    writable: true,
    value: width,
  });
}

describe("view-mode", () => {
  afterEach(() => {
    window.history.replaceState(null, "", "/");
    setViewportWidth(INITIAL_WIDTH);
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      writable: true,
      value: INITIAL_MATCH_MEDIA,
    });
    vi.restoreAllMocks();
  });

  it("parses valid ?view overrides and rejects unknown values", () => {
    expect(MOBILE_BREAKPOINT_PX).toBe(768);
    expect(parseViewOverride("?view=mobile")).toBe("mobile");
    expect(parseViewOverride("?view=desktop")).toBe("desktop");
    expect(parseViewOverride("?remoteToken=abc&view=mobile&extra=1")).toBe("mobile");
    expect(parseViewOverride("")).toBeNull();
    expect(parseViewOverride("?view=")).toBeNull();
    expect(parseViewOverride("?view=foo")).toBeNull();
    expect(parseViewOverride("?view=MOBILE")).toBeNull();
    expect(parseViewOverride("?other=desktop")).toBeNull();
  });

  it("resolves mode from URL override first and 768px breakpoint otherwise", () => {
    expect(resolveBrowserViewMode("", 768)).toBe("mobile");
    expect(resolveBrowserViewMode("", 769)).toBe("desktop");
    expect(resolveBrowserViewMode("", 375)).toBe("mobile");
    expect(resolveBrowserViewMode("", 1440)).toBe("desktop");

    expect(resolveBrowserViewMode("?view=mobile", 1440)).toBe("mobile");
    expect(resolveBrowserViewMode("?view=desktop", 375)).toBe("desktop");

    expect(resolveBrowserViewMode("?view=foo", 375)).toBe("mobile");
    expect(resolveBrowserViewMode("?view=foo", 1024)).toBe("desktop");
  });

  it("updates ?view via replaceState while preserving remoteToken and other params", () => {
    const token = "11111111-2222-4333-8444-555555555555";
    window.history.replaceState(
      { keep: true },
      "",
      `/app?remoteToken=${token}&tab=rooms#section`,
    );

    applyViewOverrideUrl("mobile");
    expect(window.location.pathname).toBe("/app");
    expect(window.location.hash).toBe("#section");
    let params = new URLSearchParams(window.location.search);
    expect(params.get("remoteToken")).toBe(token);
    expect(params.get("tab")).toBe("rooms");
    expect(params.get("view")).toBe("mobile");
    expect(window.history.state).toEqual({ keep: true });

    applyViewOverrideUrl("desktop");
    params = new URLSearchParams(window.location.search);
    expect(params.get("remoteToken")).toBe(token);
    expect(params.get("tab")).toBe("rooms");
    expect(params.getAll("view")).toEqual(["desktop"]);
  });

  it("falls back to window.innerWidth + resize when matchMedia is unavailable", () => {
    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      writable: true,
      value: undefined,
    });
    const token = "aaaaaaaa-bbbb-4ccc-8ddd-eeeeeeeeeeee";
    window.history.replaceState(null, "", `/?remoteToken=${token}`);
    setViewportWidth(375);

    const dispose = createRoot((stop) => {
      const { viewMode, setOverride } = createBrowserViewMode();
      expect(viewMode()).toBe("mobile");

      setViewportWidth(1024);
      window.dispatchEvent(new Event("resize"));
      expect(viewMode()).toBe("desktop");

      setOverride("mobile");
      expect(viewMode()).toBe("mobile");
      const params = new URLSearchParams(window.location.search);
      expect(params.get("view")).toBe("mobile");
      expect(params.get("remoteToken")).toBe(token);

      setOverride("desktop");
      expect(viewMode()).toBe("desktop");
      expect(new URLSearchParams(window.location.search).get("view")).toBe("desktop");
      return stop;
    });
    dispose();
  });

  it("listens to matchMedia change events and removes the listener on cleanup", () => {
    let listener: ((event: MediaQueryListEvent) => void) | null = null;
    const addEventListener = vi.fn((_type: string, cb: (e: MediaQueryListEvent) => void) => {
      listener = cb;
    });
    const removeEventListener = vi.fn();

    Object.defineProperty(window, "matchMedia", {
      configurable: true,
      writable: true,
      value: vi.fn((query: string) => ({
        matches: false,
        media: query,
        addEventListener,
        removeEventListener,
      })),
    });

    const dispose = createRoot((stop) => {
      const { viewMode } = createBrowserViewMode();
      expect(viewMode()).toBe("desktop");
      expect(addEventListener).toHaveBeenCalledTimes(1);

      listener?.({ matches: true } as MediaQueryListEvent);
      expect(viewMode()).toBe("mobile");

      listener?.({ matches: false } as MediaQueryListEvent);
      expect(viewMode()).toBe("desktop");
      return stop;
    });

    dispose();
    expect(removeEventListener).toHaveBeenCalledTimes(1);
  });
});
