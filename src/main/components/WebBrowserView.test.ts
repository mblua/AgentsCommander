// @vitest-environment jsdom
import { afterEach, beforeEach, describe, it, expect, vi } from "vitest";
import { render } from "solid-js/web";
import WebBrowserView, { isCovered, physicalBounds } from "./WebBrowserView";
import { webBrowserStore } from "../stores/webBrowser";
import ToastHost from "../../shared/components/ToastHost";
import { toastStore } from "../../shared/stores/toasts";

const api = vi.hoisted(() => {
  const snapshot = { url: "about:blank", title: "", loading: false, visible: true };
  return {
    show: vi.fn(async () => snapshot),
    hide: vi.fn(async () => snapshot),
    navigate: vi.fn(async () => snapshot),
    go: vi.fn(async () => undefined),
    reload: vi.fn(async () => snapshot),
    snapshot: vi.fn(async () => snapshot),
  };
});

vi.mock("../../shared/ipc", () => ({ WebBrowserAPI: api }));

const rect = (left: number, top: number, width: number, height: number) =>
  ({ left, top, width, height, right: left + width, bottom: top + height }) as DOMRect;

describe("WebBrowserView geometry", () => {
  it("scales CSS pixels by the device pixel ratio", () => {
    expect(physicalBounds(rect(10, 20, 300, 200), 1.5)).toEqual({
      x: 15,
      y: 30,
      width: 450,
      height: 300,
    });
  });

  it("is covered only by floating elements that overlap the viewport", () => {
    const viewport = rect(100, 100, 400, 300);
    expect(isCovered(viewport, [])).toBe(false);
    expect(isCovered(viewport, [rect(0, 0, 90, 90)])).toBe(false);
    expect(isCovered(viewport, [rect(500, 100, 50, 50)])).toBe(false);
    expect(isCovered(viewport, [rect(450, 350, 100, 100)])).toBe(true);
    expect(isCovered(viewport, [rect(0, 0, 2000, 2000)])).toBe(true);
  });
});

const blank = { url: "about:blank", title: "", loading: false, visible: false };
const pageB = { ...blank, url: "https://b.example/", title: "B", visible: true };

// Let IPC continuations and the real MutationObserver finish before the next frame.
const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

function defer(mock: typeof api.show) {
  let resolve!: (value: typeof blank) => void;
  let reject!: (reason: string) => void;
  const pending = new Promise<typeof blank>((yes, no) => {
    resolve = yes;
    reject = no;
  });
  mock.mockReturnValueOnce(pending);
  return {
    async finish(failure?: string) {
      if (failure) reject(failure);
      else resolve(blank);
      await settle();
    },
  };
}

describe("WebBrowserView placement", () => {
  let root: HTMLDivElement;
  let dispose: () => void;
  let resize: () => void;
  let frame: FrameRequestCallback | undefined;
  let viewport: DOMRect;
  let parent: DOMRect;
  let toolbar: DOMRect;
  let host: HTMLElement;
  let hostBox: DOMRect;
  let disposeHost: () => void;
  const observed = new Set<Element>();

  function mount() {
    dispose = render(() => WebBrowserView({}), root);
    root.querySelector(".web-browser")!.getBoundingClientRect = () => parent;
    root.querySelector(".web-browser-toolbar")!.getBoundingClientRect = () => toolbar;
    root.querySelector(".web-browser-viewport")!.getBoundingClientRect = () => viewport;
  }

  beforeEach(() => {
    vi.resetAllMocks();
    webBrowserStore.apply(blank);
    webBrowserStore.clearError();
    vi.stubGlobal("devicePixelRatio", 1);
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(callback: () => void) {
          resize = callback;
        }
        observe(element: Element) {
          observed.add(element);
        }
        disconnect() {
          observed.clear();
        }
      },
    );
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      expect(frame).toBeUndefined();
      frame = callback;
      return 1;
    });
    vi.stubGlobal("cancelAnimationFrame", () => {
      frame = undefined;
    });
    viewport = rect(100, 100, 400, 300);
    parent = rect(100, 60, 400, 340);
    toolbar = rect(100, 60, 400, 40);
    root = document.createElement("div");
    document.body.append(root);
    hostBox = rect(0, 0, 0, 0);
    disposeHost = render(() => ToastHost({}), root);
    host = document.querySelector<HTMLElement>(".toast-host")!;
    host.getBoundingClientRect = () => hostBox;
    mount();
  });

  afterEach(async () => {
    dispose();
    toastStore.clear();
    disposeHost();
    root.remove();
    await settle();
    vi.unstubAllGlobals();
  });

  async function tick() {
    await Promise.resolve();
    const callback = frame;
    frame = undefined;
    expect(callback).toBeDefined();
    callback!(0);
    await settle();
  }

  function overlay(name: string, box: DOMRect) {
    const element = document.createElement("div");
    element.className = name;
    element.getBoundingClientRect = () => box;
    root.append(element);
    return element;
  }

  function shown(x: number, y: number, width: number, height: number) {
    expect(api.show).toHaveBeenLastCalledWith({ x, y, width, height });
  }

  function counts(shows: number, hides: number) {
    expect(api.hide).toHaveBeenCalledTimes(hides);
    expect(api.show).toHaveBeenCalledTimes(shows);
  }

  it("fits beside the web server menu and hides only behind the modal", async () => {
    await tick();
    counts(1, 0);
    shown(100, 100, 400, 300);
    const menu = overlay("webserver-dropdown", rect(0, 0, 90, 90));
    await tick();
    counts(1, 0);
    menu.remove();
    await tick();
    counts(1, 0);

    menu.getBoundingClientRect = () => rect(450, 350, 100, 100);
    root.append(menu);
    await tick();
    counts(2, 0);
    shown(100, 100, 348, 300);
    menu.remove();
    await tick();
    counts(3, 0);
    shown(100, 100, 400, 300);

    root.append(menu);
    await tick();
    counts(4, 0);
    shown(100, 100, 348, 300);
    const modal = overlay("modal-overlay", rect(0, 0, 800, 600));
    await tick();
    counts(4, 1);
    await tick();
    counts(4, 1);
    menu.remove();
    await tick();
    counts(4, 1);
    modal.remove();
    await tick();
    counts(5, 1);
    shown(100, 100, 400, 300);
    expect(api.navigate).not.toHaveBeenCalled();
    expect(api.reload).not.toHaveBeenCalled();
  });

  it("tracks one flyout across contact, clamping, flipping, resizing and removal", async () => {
    const menu = overlay("session-context-menu", rect(500, 100, 100, 300));
    const flyout = overlay("session-context-flyout", rect(700, 100, 100, 300));
    await tick();
    shown(100, 100, 400, 300);
    flyout.getBoundingClientRect = () => rect(400, 100, 100, 300);
    await tick();
    shown(100, 100, 298, 300);
    flyout.getBoundingClientRect = () => rect(90, 100, 100, 300);
    await tick();
    shown(192, 100, 308, 300);
    flyout.getBoundingClientRect = () => rect(90, 100, 140, 300);
    await tick();
    shown(232, 100, 268, 300);
    resize();
    resize();
    await tick();
    counts(4, 0);

    menu.getBoundingClientRect = () => rect(450, 100, 100, 300);
    await tick();
    shown(232, 100, 216, 300);
    flyout.remove();
    await tick();
    shown(100, 100, 348, 300);
    menu.remove();
    await tick();
    shown(100, 100, 400, 300);
    counts(7, 0);
    expect(frame).toBeUndefined();
    expect(api.navigate).not.toHaveBeenCalled();
    expect(api.reload).not.toHaveBeenCalled();
  });

  it.each([false, true])("breaks equal-area ties with reversed order %s", async (reverse) => {
    viewport = rect(0, 0, 100, 100);
    const strips = [rect(30, 0, 5, 100), rect(65, 0, 5, 100)];
    if (reverse) strips.reverse();
    const left = overlay("session-context-menu", strips[0]);
    const right = overlay("session-context-flyout", strips[1]);
    await tick();
    shown(0, 0, 28, 100);
    left.getBoundingClientRect = () => rect(0, 30, 100, 5);
    right.getBoundingClientRect = () => rect(0, 65, 100, 5);
    await tick();
    shown(0, 0, 100, 28);
    // Same area and origin, so prefer the wider gap.
    left.getBoundingClientRect = () => rect(52, 52, 48, 48);
    right.remove();
    await tick();
    shown(0, 0, 100, 50);
  });

  it("finds the middle band between overlapping and clipped menus", async () => {
    viewport = rect(0, 0, 100, 100);
    overlay("layout-dropdown", rect(-20, -5, 80, 25));
    overlay("action-bar-menu", rect(50, 0, 80, 20));
    overlay("webserver-dropdown", rect(0, 80, 100, 60));
    await tick();
    shown(0, 22, 100, 56);
  });

  it("ignores empty and invisible boxes but includes opacity-zero animation", async () => {
    const menu = overlay("layout-dropdown", rect(200, 200, 0, 40));
    const modal = overlay("confirm-overlay", rect(200, 200, 40, 0));
    await tick();
    shown(100, 100, 400, 300);
    menu.getBoundingClientRect = () => rect(400, 100, 100, 300);
    modal.getBoundingClientRect = () => rect(200, 200, 40, 40);
    menu.style.visibility = "hidden";
    modal.style.visibility = "collapse";
    await tick();
    counts(1, 0);
    menu.style.visibility = "visible";
    menu.style.opacity = "0";
    await tick();
    counts(2, 0);
    shown(100, 100, 298, 300);
    modal.style.visibility = "visible";
    await tick();
    counts(2, 1);
  });

  it("hides for subpixel space or full obstruction, allowing exactly one pixel", async () => {
    await tick();
    viewport = rect(100, 100, 0.9, 300);
    resize();
    await tick();
    counts(1, 1);
    viewport = rect(100, 100, 400, 0.9);
    resize();
    await tick();
    counts(1, 1);
    viewport = rect(100, 100, 400, 300);
    const menu = overlay("action-bar-menu", viewport);
    await tick();
    counts(1, 1);
    menu.getBoundingClientRect = () => rect(103, 0, 600, 500);
    await tick();
    shown(100, 100, 1, 300);
    menu.getBoundingClientRect = () => rect(102.9, 0, 600, 500);
    await tick();
    counts(2, 2);
  });

  it("never polls the persistent indicator alone and cancels the final frame", async () => {
    const indicator = overlay("ac-wg-header-blocked-menu", rect(0, 0, 20, 20));
    await tick();
    expect(frame).toBeUndefined();
    indicator.getBoundingClientRect = () => viewport;
    resize();
    await tick();
    counts(1, 1);
    expect(frame).toBeUndefined();
    overlay("layout-dropdown", viewport);
    await tick();
    expect(frame).toBeDefined();
    const stale = frame!;
    dispose();
    expect(frame).toBeUndefined();
    expect(observed.size).toBe(0);
    stale(0);
    resize();
    window.dispatchEvent(new Event("resize"));
    expect(frame).toBeUndefined();
    counts(1, 2);
  });

  it("compares exact physical bounds and DPR even when rounded coordinates match", async () => {
    vi.stubGlobal("devicePixelRatio", 1.25);
    viewport = rect(8, 16, 160, 80);
    await tick();
    shown(10, 20, 200, 100);
    vi.stubGlobal("devicePixelRatio", 2);
    viewport = rect(5, 10, 100, 50);
    resize();
    await tick();
    counts(2, 0);
    viewport = rect(5.3, 10, 100, 50);
    resize();
    await tick();
    shown(10.6, 20, 200, 100);
    viewport = rect(5.7, 10, 100, 50);
    resize();
    await tick();
    shown(11.4, 20, 200, 100);
    counts(4, 0);
  });

  it("serializes placement and keeps only the latest intent, even a reversal", async () => {
    await tick();
    const moving = defer(api.show);
    const menu = overlay("session-context-menu", rect(430, 100, 100, 300));
    await tick();
    shown(100, 100, 328, 300);
    menu.getBoundingClientRect = () => viewport;
    await tick();
    menu.getBoundingClientRect = () => rect(400, 100, 100, 300);
    await tick();
    menu.remove();
    await tick();
    counts(2, 0);
    await moving.finish();
    counts(3, 0);
    shown(100, 100, 400, 300);

    const hiding = defer(api.hide);
    const modal = overlay("modal-overlay", viewport);
    await tick();
    modal.remove();
    root.append(menu);
    await tick();
    menu.getBoundingClientRect = () => rect(300, 100, 100, 300);
    await tick();
    counts(3, 1);
    await hiding.finish();
    counts(4, 1);
    shown(100, 100, 198, 300);
  });

  it.each(["menu", "parent", "toolbar", "window", "replacement", "toast"])(
    "suppresses banner reflow until external change to %s",
    async (change) => {
      expect(observed).toEqual(
        new Set([
          root.querySelector(".web-browser"),
          root.querySelector(".web-browser-toolbar"),
          root.querySelector(".web-browser-viewport"),
          host,
        ]),
      );
      const menu = overlay("layout-dropdown", rect(450, 100, 100, 300));
      const moving = defer(api.show);
      const fallback = defer(api.hide);
      await tick();
      // GTK may publish a rollback snapshot with unchanged page values.
      webBrowserStore.apply({ ...blank, visible: true });
      await moving.finish("placement rejected");
      expect(root.querySelector('[role="alert"]')?.textContent).toBe("placement rejected");
      counts(1, 1);
      viewport = rect(100, 124, 400, 276);
      resize();
      await tick();
      counts(1, 1);
      await fallback.finish();
      for (const height of [276, 300, 276]) {
        viewport = rect(100, 400 - height, 400, height);
        resize();
        await tick();
      }
      counts(1, 1);

      if (change === "menu") menu.getBoundingClientRect = () => rect(400, 100, 100, 300);
      if (change === "parent") {
        parent = rect(100, 60, 420, 340);
        resize();
      }
      if (change === "toolbar") {
        toolbar = rect(100, 60, 400, 42);
        resize();
      }
      if (change === "toast") {
        hostBox = rect(0, 500, 10, 10);
        toastStore.error("late");
      }
      if (change === "window") window.dispatchEvent(new Event("resize"));
      if (change === "replacement") {
        menu.remove();
        overlay("layout-dropdown", rect(450, 100, 100, 300));
      }
      await tick();
      await tick();
      counts(2, 1);
      shown(100, 124, change === "menu" ? 298 : 348, 276);
      expect(webBrowserStore.error).toBe("placement rejected");
    },
  );

  it("keeps the original error when fallback fails and still recovers", async () => {
    const menu = overlay("layout-dropdown", rect(400, 100, 100, 300));
    api.show.mockRejectedValueOnce("primary");
    api.hide.mockRejectedValueOnce("secondary");
    await tick();
    await tick();
    counts(1, 1);
    expect(webBrowserStore.error).toBe("primary");
    menu.remove();
    await tick();
    counts(2, 1);
    shown(100, 100, 400, 300);
  });

  it("latches an ordinary hide failure and retries only on an external revision", async () => {
    await tick();
    api.hide.mockRejectedValueOnce("cannot hide");
    const menu = overlay("action-bar-menu", viewport);
    await tick();
    expect(webBrowserStore.error).toBe("cannot hide");
    viewport = rect(100, 124, 400, 276);
    resize();
    await tick();
    await tick();
    counts(1, 1);
    window.dispatchEvent(new Event("resize"));
    await tick();
    counts(1, 2);
    menu.remove();
    await tick();
    shown(100, 124, 400, 276);
    counts(2, 2);
  });

  it.each(["before rejection", "during fallback", "reversal"])(
    "preserves a changed revision %s and remeasures before draining",
    async (when) => {
      const moving = defer(api.show);
      const fallback = defer(api.hide);
      const original = rect(450, 100, 100, 300);
      const menu = overlay("session-context-flyout", original);
      await tick();
      menu.getBoundingClientRect = () => rect(410, 100, 100, 300);
      if (when === "reversal") {
        await tick();
        menu.getBoundingClientRect = () => original;
        await tick();
      }
      counts(1, 0);
      await moving.finish("superseded");
      counts(1, 1);
      expect(webBrowserStore.error).toBeNull();
      if (when === "during fallback") {
        menu.getBoundingClientRect = () => rect(390, 100, 100, 300);
        await tick();
        menu.getBoundingClientRect = () => rect(360, 100, 100, 300);
      }
      viewport = rect(100, 124, 400, 276);
      counts(1, 1);
      await fallback.finish();
      await tick();
      counts(2, 1);
      const width = when === "reversal" ? 348 : when === "during fallback" ? 258 : 308;
      shown(100, 124, width, 276);
    },
  );

  it("releases a current failure if a menu first moves during fallback", async () => {
    api.show.mockRejectedValueOnce("primary");
    const fallback = defer(api.hide);
    const menu = overlay("layout-dropdown", rect(450, 100, 100, 300));
    await tick();
    counts(1, 1);
    expect(webBrowserStore.error).toBe("primary");
    menu.getBoundingClientRect = () => rect(400, 100, 100, 300);
    viewport = rect(100, 124, 400, 276);
    await fallback.finish();
    counts(2, 1);
    shown(100, 124, 298, 276);
  });

  async function navigateThenFail() {
    api.navigate.mockResolvedValueOnce(pageB);
    const url = root.querySelector("input")!;
    url.value = pageB.url;
    url.dispatchEvent(new Event("input", { bubbles: true }));
    root.querySelector<HTMLButtonElement>(".web-browser-go")!.click();
    await settle();
    expect(webBrowserStore.url).toBe(pageB.url);
    api.reload.mockRejectedValueOnce("reload failed");
    root.querySelector<HTMLButtonElement>('[aria-label="Refresh"]')!.click();
    await settle();
    expect(webBrowserStore.error).toBe("reload failed");
  }

  for (const operation of ["show", "hide"] as const) {
    it.each([false, true])(
      `protects page B and its toolbar error from delayed ${operation} (reject %s)`,
      async (reject) => {
        if (operation === "hide") {
          await tick();
          overlay("modal-overlay", viewport);
        }
        const delayed = defer(api[operation]);
        await tick();
        await navigateThenFail();
        await delayed.finish(reject ? "late error" : undefined);
        resize();
        await tick();
        counts(1, operation === "hide" || reject ? 1 : 0);
        expect(webBrowserStore.url).toBe(pageB.url);
        expect(webBrowserStore.title).toBe("B");
        expect(webBrowserStore.error).toBe("reload failed");
      },
    );

    it.each([false, true])(
      `waits for disposed ${operation} and cleanup before showing a remount (reject %s)`,
      async (reject) => {
        if (operation === "hide") {
          await tick();
          overlay("modal-overlay", viewport);
        }
        const delayed = defer(api[operation]);
        await tick();
        const cleanup = defer(api.hide);
        dispose();
        root.replaceChildren();
        mount();
        await tick();
        await navigateThenFail();
        const ordinary = operation === "hide" ? 1 : 0;
        counts(1, ordinary);
        await delayed.finish(reject ? "disposed" : undefined);
        counts(1, ordinary + 1);
        viewport = rect(100, 124, 400, 276);
        resize();
        await tick();
        counts(1, ordinary + 1);
        await cleanup.finish(reject ? "cleanup" : undefined);
        counts(2, ordinary + 1);
        shown(100, 124, 400, 276);
        expect(webBrowserStore.url).toBe(pageB.url);
        expect(webBrowserStore.error).toBe("reload failed");
      },
    );
  }

  it("protects an independent same-URL page event without a toolbar action", async () => {
    const moving = defer(api.show);
    await tick();
    webBrowserStore.apply({ ...blank, title: "Updated", loading: true });
    await moving.finish("stale");
    counts(1, 1);
    expect(webBrowserStore.title).toBe("Updated");
    expect(webBrowserStore.loading).toBe(true);
    expect(webBrowserStore.error).toBeNull();
  });

  it("keeps placement errors out of a pending toolbar action", async () => {
    const loading = defer(api.reload);
    root.querySelector<HTMLButtonElement>('[aria-label="Refresh"]')!.click();
    api.show.mockRejectedValueOnce("while loading");
    await tick();
    counts(1, 1);
    expect(webBrowserStore.error).toBeNull();
    await loading.finish("toolbar");
    expect(webBrowserStore.error).toBe("toolbar");
  });

  function noNavigation() {
    expect(api.navigate).not.toHaveBeenCalled();
    expect(api.reload).not.toHaveBeenCalled();
  }

  it("follows a lasting toast without polling", async () => {
    await tick();
    const push = (message: string) =>
      toastStore.warning(message, { tag: "blocked", pinned: true, durationMs: null });
    hostBox = rect(250, 340, 420, 48);
    push("waiting");
    await tick();
    shown(100, 100, 400, 238);
    expect(frame).toBeUndefined();
    hostBox = rect(250, 320, 420, 68);
    push("waiting with a longer text");
    await settle();
    expect(frame).toBeUndefined();
    expect(observed.has(host)).toBe(true);
    resize();
    await tick();
    shown(100, 100, 400, 218);
    hostBox = rect(250, 264, 420, 124);
    toastStore.error("one more");
    await tick();
    shown(100, 100, 400, 162);
    hostBox = rect(0, 0, 0, 0);
    toastStore.clear();
    await tick();
    shown(100, 100, 400, 300);
    counts(5, 0);
    noNavigation();
    expect(frame).toBeUndefined();
  });

  it("avoids a menu and a toast at once", async () => {
    hostBox = rect(250, 340, 420, 48);
    toastStore.error("x");
    const menu = overlay("session-context-menu", rect(450, 100, 100, 100));
    await tick();
    shown(100, 100, 348, 238);
    expect(frame).toBeDefined();
    menu.remove();
    await tick();
    shown(100, 100, 400, 238);
    expect(frame).toBeUndefined();
  });

  it("uses the gap beside a tall stack and hides without one", async () => {
    hostBox = rect(250, 90, 420, 298);
    toastStore.error("x");
    await tick();
    shown(100, 100, 148, 300);
    hostBox = rect(90, 90, 420, 310);
    resize();
    await tick();
    counts(1, 1);
    hostBox = rect(0, 0, 0, 0);
    toastStore.clear();
    await tick();
    shown(100, 100, 400, 300);
  });

  it.each(["toast-error", "toast-success", "toast-warning", "toast-info"])(
    "makes room for the short notice %s",
    async (name) => {
      const notice = overlay(name, rect(250, 360, 300, 28));
      await tick();
      shown(100, 100, 400, 258);
      notice.remove();
      await tick();
      shown(100, 100, 400, 300);
      counts(2, 0);
      expect(frame).toBeUndefined();
    },
  );
});

describe("WebBrowserView Go button", () => {
  it("navigates to the typed URL like Enter does", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    const root = document.createElement("div");
    document.body.appendChild(root);
    const dispose = render(() => WebBrowserView({}), root);
    try {
      const url = root.querySelector<HTMLInputElement>('[data-ac-testid="webBrowser.url"]')!;
      url.value = "  example.com  ";
      url.dispatchEvent(new Event("input", { bubbles: true }));
      root.querySelector<HTMLButtonElement>('[data-ac-testid="webBrowser.go"]')!.click();
      expect(api.navigate).toHaveBeenCalledWith("example.com");
    } finally {
      dispose();
      root.remove();
      vi.unstubAllGlobals();
    }
  });
});

describe("WebBrowserView rejected URL", () => {
  it("shows the backend error after Go", async () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    api.navigate.mockRejectedValueOnce("unsupported url: javascript:alert(1)");
    const root = document.createElement("div");
    document.body.appendChild(root);
    const dispose = render(() => WebBrowserView({}), root);
    try {
      const url = root.querySelector<HTMLInputElement>('[data-ac-testid="webBrowser.url"]')!;
      url.value = "javascript:alert(1)";
      url.dispatchEvent(new Event("input", { bubbles: true }));
      root.querySelector<HTMLButtonElement>('[data-ac-testid="webBrowser.go"]')!.click();
      await vi.waitFor(() =>
        expect(root.querySelector('[data-ac-testid="webBrowser.error"]')?.textContent).toBe(
          "unsupported url: javascript:alert(1)",
        ),
      );
    } finally {
      dispose();
      root.remove();
      vi.unstubAllGlobals();
    }
  });
});

describe("WebBrowserView typed URL", () => {
  it("keeps the typed URL when the field blurs before Go and when a snapshot arrives", async () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    api.navigate.mockClear();
    const root = document.createElement("div");
    document.body.appendChild(root);
    const dispose = render(() => WebBrowserView({}), root);
    try {
      const url = root.querySelector<HTMLInputElement>('[data-ac-testid="webBrowser.url"]')!;
      url.focus();
      url.value = "example.com";
      url.dispatchEvent(new Event("input", { bubbles: true }));
      // A mouse click on Go blurs the field first; the show/hide snapshot of
      // the current page must not overwrite the text either.
      url.blur();
      webBrowserStore.apply({ url: "about:blank", title: "", loading: false, visible: false });
      expect(url.value).toBe("example.com");
      root.querySelector<HTMLButtonElement>('[data-ac-testid="webBrowser.go"]')!.click();
      expect(api.navigate).toHaveBeenCalledWith("example.com");
    } finally {
      dispose();
      root.remove();
      vi.unstubAllGlobals();
    }
  });
});
