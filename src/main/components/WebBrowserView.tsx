import {
  Component,
  Show,
  createEffect,
  createMemo,
  createSignal,
  on,
  onCleanup,
  onMount,
  untrack,
} from "solid-js";
import { WebBrowserAPI, type WebBrowserBounds } from "../../shared/ipc";
import { webBrowserStore } from "../stores/webBrowser";

// The native window paints above the DOM. Hide behind blocking overlays and fit
// beside menus and toasts, leaving room for independent position and size rounding.
const BLOCKING_SELECTOR = [
  ".modal-overlay",
  ".confirm-overlay",
  ".lock-conflict-overlay",
  ".agent-update-overlay",
  ".ctx-files-overlay",
  ".spec-board-modal-overlay",
  ".screenshot-overlay",
  ".ac-wg-header-blocked-menu",
].join(", ");

const MENU_SELECTOR = [
  ".action-bar-menu",
  ".layout-dropdown",
  ".webserver-dropdown",
  ".session-context-menu",
  ".session-context-flyout",
  // One-line notices that remove themselves after 3 s.
  ".toast-error",
  ".toast-success",
  ".toast-warning",
  ".toast-info",
].join(", ");

// A toast can stay until dismissed, so following it frame by frame would never stop.
// Its host moves only when it or the window changes size, and both schedule a measure.
const TOAST_SELECTOR = ".toast-host";

function overlaps(a: DOMRect, b: DOMRect): boolean {
  return a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
}

/** CSS-pixel rect → physical pixels; devicePixelRatio folds in OS scale and zoom. */
export function physicalBounds(rect: DOMRect, ratio: number): WebBrowserBounds {
  return {
    x: rect.left * ratio,
    y: rect.top * ratio,
    width: rect.width * ratio,
    height: rect.height * ratio,
  };
}

export function isCovered(viewport: DOMRect, blockers: DOMRect[]): boolean {
  return blockers.some((box) => overlaps(viewport, box));
}

// Every maximal rectangle starts and ends at a viewport or obstacle edge.
// Within each horizontal band the union of the blocked X intervals leaves the gaps.
function largestFreeRect(viewport: DOMRect, boxes: DOMRect[]): DOMRect | null {
  const obstacles = boxes
    .filter((box) => overlaps(viewport, box))
    .map((box) => ({
      left: Math.max(viewport.left, box.left - 2),
      right: Math.min(viewport.right, box.right + 2),
      top: Math.max(viewport.top, box.top - 2),
      bottom: Math.min(viewport.bottom, box.bottom + 2),
    }))
    .sort((a, b) => a.left - b.left);
  if (!obstacles.length) return viewport;

  const edges = new Set([viewport.top, viewport.bottom]);
  for (const box of obstacles) {
    edges.add(box.top);
    edges.add(box.bottom);
  }

  let best: DOMRect | null = null;
  let area = 0;
  const consider = (left: number, top: number, width: number, height: number) => {
    if (width < 1 || height < 1) return;
    const size = width * height;
    if (best) {
      // Prefer more area, then the topmost, leftmost and finally widest gap.
      const rank = size - area || best.top - top || best.left - left || width - best.width;
      if (rank <= 0) return;
    }
    best = new DOMRect(left, top, width, height);
    area = size;
  };

  for (const top of edges) {
    for (const bottom of edges) {
      if (bottom - top < 1) continue;
      let left = viewport.left;
      for (const box of obstacles) {
        if (box.bottom <= top || box.top >= bottom) continue;
        consider(left, top, box.left - left, bottom - top);
        left = Math.max(left, box.right);
      }
      consider(left, top, viewport.right - left, bottom - top);
    }
  }
  return best;
}

type Inputs = (number | Element | string)[];

function recordBox(inputs: Inputs, box: DOMRect) {
  inputs.push(box.left, box.top, box.width, box.height);
}

function visibleBoxes(elements: NodeListOf<Element>, inputs: Inputs): DOMRect[] {
  const boxes: DOMRect[] = [];
  for (const element of elements) {
    inputs.push(element);
    const box = element.getBoundingClientRect();
    if (!box.width || !box.height) continue;
    const { visibility } = getComputedStyle(element);
    if (visibility === "hidden" || visibility === "collapse") continue;
    recordBox(inputs, box);
    boxes.push(box);
  }
  return boxes;
}

type Target = { bounds: WebBrowserBounds; ratio: number } | null;

function sameTarget(a: Target | undefined, b: Target): boolean {
  if (!a || !b) return a === b;
  return (
    a.ratio === b.ratio &&
    a.bounds.x === b.bounds.x &&
    a.bounds.y === b.bounds.y &&
    a.bounds.width === b.bounds.width &&
    a.bounds.height === b.bounds.height
  );
}

interface Pane {
  measure: () => void;
  target?: Target;
  revision: number;
  failedRevision?: number;
  pageRevision: number;
  actions: number;
}

// There is one native pane, even across disposals. A cleanup or fallback hide
// takes priority over the newest measured target. Only events publish page state here.
let owner: Pane | undefined;
let confirmed: Target | undefined = null; // null = hidden, undefined = unknown
let hideRequired = false;
let placing = false;

interface PlacementStep {
  pane: Pane | undefined;
  forced: boolean;
  target: Target;
  revision: number | undefined;
  pageRevision: number | undefined;
}

function nextPlacementStep(): PlacementStep | null {
  const pane = owner;
  const forced = hideRequired;
  const target = forced ? null : pane?.target;
  if (target === undefined) return null;
  const revision = pane?.revision;
  if (!forced && (pane?.failedRevision === revision || sameTarget(confirmed, target))) {
    return null;
  }
  return { pane, forced, target, revision, pageRevision: pane?.pageRevision };
}

async function applyPlacementTarget(target: Target): Promise<void> {
  if (target) await WebBrowserAPI.show(target.bounds);
  else await WebBrowserAPI.hide();
  confirmed = target;
}

function handlePlacementError(step: PlacementStep, error: unknown): void {
  confirmed = undefined;
  if (step.target) hideRequired = true;
  const { pane } = step;
  if (step.forced || !pane || pane !== owner) return;
  pane.measure();
  if (pane.revision !== step.revision) return;
  // Latch before the error banner can resize the viewport.
  pane.failedRevision = step.revision;
  if (pane.pageRevision === step.pageRevision && !pane.actions && !webBrowserStore.error) {
    webBrowserStore.fail(error);
  }
}

async function drainPlacement() {
  if (placing) return;
  placing = true;
  try {
    while (true) {
      const step = nextPlacementStep();
      if (!step) return;

      hideRequired = false;
      try {
        await applyPlacementTarget(step.target);
      } catch (error) {
        handlePlacementError(step, error);
      }
      if (step.forced && owner?.target !== undefined) owner.measure();
    }
  } finally {
    placing = false;
  }
}

const WebBrowserView: Component = () => {
  let viewportRef: HTMLDivElement | undefined;
  let inputRef: HTMLInputElement | undefined;
  let frame = 0;
  let parentRef: HTMLDivElement | undefined;
  let toolbarRef: HTMLFormElement | undefined;
  const [draft, setDraft] = createSignal("");
  // True while the URL bar holds text the user typed and has not submitted.
  const [dirty, setDirty] = createSignal(false);
  const pageUrl = createMemo(() => webBrowserStore.url);
  const showPage = () => setDraft(pageUrl() === "about:blank" ? "" : pageUrl());

  // Follow page changes unless the user has typed. Blur must keep the text: a
  // mouse click on Go blurs the field before the form submits.
  createEffect(
    on(pageUrl, () => {
      if (!untrack(dirty)) showPage();
    }),
  );

  // Native rollback can republish identical values. Count only real page changes.
  const title = createMemo(() => webBrowserStore.title);
  const loading = createMemo(() => webBrowserStore.loading);
  createEffect(
    on([pageUrl, title, loading, () => webBrowserStore.error], () => {
      pane.pageRevision++;
    }),
  );

  const run = (call: Promise<unknown>) => {
    call
      .then((result) => {
        if (result && typeof result === "object" && "url" in result) {
          webBrowserStore.apply(result as Parameters<typeof webBrowserStore.apply>[0]);
        }
      })
      .catch((e) => webBrowserStore.fail(e))
      .finally(() => {
        pane.actions--;
        pane.pageRevision++;
      });
  };

  const act = (start: () => Promise<unknown>) => {
    pane.actions++;
    pane.pageRevision++;
    webBrowserStore.clearError();
    run(start());
  };

  let windowResizes = 0;
  let previous: Inputs = [];
  const pane: Pane = {
    revision: 0,
    pageRevision: 0,
    actions: 0,
    measure() {
      if (!viewportRef || !parentRef || !toolbarRef) return;
      const ratio = window.devicePixelRatio || 1;
      // The banner changes only the viewport. Use the space before that
      // reflow to decide whether a failed placement can be retried.
      const inputs: Inputs = [windowResizes, ratio];
      recordBox(inputs, parentRef.getBoundingClientRect());
      recordBox(inputs, toolbarRef.getBoundingClientRect());
      const mounted = document.querySelectorAll(MENU_SELECTOR);
      if (mounted.length) schedule();
      const boxes = visibleBoxes(mounted, inputs);
      boxes.push(...visibleBoxes(document.querySelectorAll(TOAST_SELECTOR), inputs));
      inputs.push("blockers");
      const blockers = visibleBoxes(document.querySelectorAll(BLOCKING_SELECTOR), inputs);
      if (inputs.length !== previous.length || inputs.some((v, i) => v !== previous[i])) {
        pane.revision++;
        previous = inputs;
      }

      const rect = viewportRef.getBoundingClientRect();
      const hide = rect.width < 1 || rect.height < 1 || isCovered(rect, blockers);
      const free = hide ? null : largestFreeRect(rect, boxes);
      pane.target = free ? { bounds: physicalBounds(free, ratio), ratio } : null;
    },
  };

  const sync = () => {
    frame = 0;
    if (owner !== pane) return;
    pane.measure();
    void drainPlacement();
  };

  const schedule = () => {
    if (owner === pane && !frame) frame = requestAnimationFrame(sync);
  };

  const windowResize = () => {
    windowResizes++;
    schedule();
  };

  onMount(() => {
    if (owner) hideRequired = true;
    owner = pane;
    const resize = new ResizeObserver(schedule);
    if (viewportRef) resize.observe(viewportRef);
    if (parentRef) resize.observe(parentRef);
    if (toolbarRef) resize.observe(toolbarRef);
    const toasts = document.querySelector(TOAST_SELECTOR);
    if (toasts) resize.observe(toasts);
    const mutations = new MutationObserver(schedule);
    mutations.observe(document.body, { childList: true, subtree: true });
    window.addEventListener("resize", windowResize);
    schedule();
    onCleanup(() => {
      resize.disconnect();
      mutations.disconnect();
      window.removeEventListener("resize", windowResize);
      if (frame) cancelAnimationFrame(frame);
      if (owner !== pane) return;
      owner = undefined;
      hideRequired = true;
      void drainPlacement();
    });
  });

  const submit = (e: Event) => {
    e.preventDefault();
    const url = draft().trim();
    if (!url) return;
    setDirty(false);
    inputRef?.blur();
    act(() => WebBrowserAPI.navigate(url));
  };

  return (
    <div
      ref={parentRef}
      class="web-browser"
      data-ac-testid="main.webBrowser"
      data-ac-role="surface"
    >
      <form ref={toolbarRef} class="web-browser-toolbar" onSubmit={submit}>
        <button
          type="button"
          class="web-browser-btn"
          title="Back"
          aria-label="Back"
          onClick={() => act(() => WebBrowserAPI.go(-1))}
          data-ac-testid="webBrowser.back"
          data-ac-role="button"
        >
          &#x2190;
        </button>
        <button
          type="button"
          class="web-browser-btn"
          title="Forward"
          aria-label="Forward"
          onClick={() => act(() => WebBrowserAPI.go(1))}
          data-ac-testid="webBrowser.forward"
          data-ac-role="button"
        >
          &#x2192;
        </button>
        <button
          type="button"
          class="web-browser-btn"
          classList={{ loading: webBrowserStore.loading }}
          title="Refresh"
          aria-label="Refresh"
          onClick={() => act(() => WebBrowserAPI.reload())}
          data-ac-testid="webBrowser.reload"
          data-ac-role="button"
          data-ac-state={webBrowserStore.loading ? "loading" : "idle"}
        >
          &#x21BB;
        </button>
        <input
          ref={inputRef}
          class="web-browser-url"
          type="text"
          spellcheck={false}
          placeholder="Enter a URL or an absolute file path"
          aria-label="URL"
          title={webBrowserStore.title || webBrowserStore.url}
          value={draft()}
          onInput={(e) => {
            setDraft(e.currentTarget.value);
            setDirty(true);
          }}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            setDirty(false);
            showPage();
            e.currentTarget.blur();
          }}
          data-ac-testid="webBrowser.url"
          data-ac-role="input"
        />
        <button
          type="submit"
          class="web-browser-go"
          title="Go"
          aria-label="Go"
          data-ac-testid="webBrowser.go"
          data-ac-role="button"
        >
          Go
        </button>
      </form>
      <Show when={webBrowserStore.error}>
        <div class="web-browser-error" role="alert" data-ac-testid="webBrowser.error">
          {webBrowserStore.error}
        </div>
      </Show>
      <div ref={viewportRef} class="web-browser-viewport" data-ac-testid="webBrowser.viewport" />
    </div>
  );
};

export default WebBrowserView;
