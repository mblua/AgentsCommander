// @vitest-environment jsdom
import { describe, it, expect, vi } from "vitest";
import { render } from "solid-js/web";
import WebBrowserView, { isCovered, physicalBounds } from "./WebBrowserView";
import { webBrowserStore } from "../stores/webBrowser";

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
const floating = (r: DOMRect) => ({ getBoundingClientRect: () => r }) as Element;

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
    expect(isCovered(viewport, [floating(rect(0, 0, 90, 90))])).toBe(false);
    expect(isCovered(viewport, [floating(rect(500, 100, 50, 50))])).toBe(false);
    expect(isCovered(viewport, [floating(rect(450, 350, 100, 100))])).toBe(true);
    expect(isCovered(viewport, [floating(rect(0, 0, 2000, 2000))])).toBe(true);
  });
});

describe("WebBrowserView visibility", () => {
  it("hides for an overlapping web server menu until the last overlay closes", async () => {
    vi.clearAllMocks();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
    let pending: FrameRequestCallback | undefined;
    vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
      pending = callback;
      return 1;
    });
    const checkFrame = async (shows: number, hides: number) => {
      // Let the real MutationObserver schedule the next frame.
      await Promise.resolve();
      const frame = pending;
      pending = undefined;
      expect(frame).toBeDefined();
      frame!(0);
      expect(api.hide).toHaveBeenCalledTimes(hides);
      expect(api.show).toHaveBeenCalledTimes(shows);
      expect(api.show).toHaveBeenLastCalledWith({ x: 100, y: 100, width: 400, height: 300 });
    };

    const root = document.createElement("div");
    const menu = document.createElement("div");
    menu.className = "webserver-dropdown";
    const modal = document.createElement("div");
    modal.className = "modal-overlay";
    modal.getBoundingClientRect = () => rect(0, 0, 800, 600);
    document.body.append(root);
    let dispose: (() => void) | undefined;
    try {
      dispose = render(() => WebBrowserView({}), root);
      const viewport = root.querySelector('[data-ac-testid="webBrowser.viewport"]')!;
      viewport.getBoundingClientRect = () => rect(100, 100, 400, 300);
      await checkFrame(1, 0);

      menu.getBoundingClientRect = () => rect(0, 0, 90, 90);
      document.body.append(menu);
      await checkFrame(1, 0);
      menu.remove();
      await checkFrame(1, 0);

      menu.getBoundingClientRect = () => rect(450, 350, 100, 100);
      document.body.append(menu);
      await checkFrame(1, 1);
      menu.remove();
      await checkFrame(2, 1);

      document.body.append(menu);
      await checkFrame(2, 2);
      document.body.append(modal);
      await checkFrame(2, 2);
      menu.remove();
      await checkFrame(2, 2);
      modal.remove();
      await checkFrame(3, 2);
      expect(api.navigate).not.toHaveBeenCalled();
      expect(api.reload).not.toHaveBeenCalled();
    } finally {
      dispose?.();
      menu.remove();
      modal.remove();
      root.remove();
      vi.unstubAllGlobals();
    }
  });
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
