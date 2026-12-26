// When the auto-hiding group rail comes out over the list and when it hides again.
import {
  createEffect, createMemo, createSignal, on, onCleanup, untrack, type Accessor,
} from "solid-js";
import type { MainSidebarSide } from "../shared/types";

const SHOW_AFTER_MS = 150;
const HIDE_AFTER_MS = 300;
/** The zone goes on past the edge: a fast mouse can report a point outside the window. */
const BEYOND_EDGE_PX = 40;

interface RailParts {
  /** The body of the sidebar; the rail is on one of its edges. */
  body: HTMLElement;
  /** What stays visible on that edge while the rail is hidden. */
  strip: HTMLElement;
  rail: HTMLElement;
}

interface RailRevealOptions {
  side: Accessor<MainSidebarSide>;
  active: Accessor<boolean>;
  /** Something in the rail is in use: it must not hide. */
  held: Accessor<boolean>;
  /** Read on each event, because changing sides mounts the strip and the rail again. */
  parts: () => RailParts;
}

export function createRailReveal(options: RailRevealOptions) {
  // Both come from the settings, which are replaced whole on each reload: only a real change of
  // these values may put the rail away.
  const side = createMemo(options.side);
  const active = createMemo(options.active);
  const [out, setOut] = createSignal(false);
  let timer: number | undefined;
  /** The mouse left the zone since the rail came out. False if the mouse was not used. */
  let mouseAway = false;

  const cancelWait = (): void => {
    window.clearTimeout(timer);
    timer = undefined;
  };
  const settle = (next: boolean): void => {
    cancelWait();
    setOut(next);
  };
  const hide = (): void => {
    const { strip, rail } = options.parts();
    // An element that stops being visible drops the focus.
    if (rail.contains(document.activeElement)) strip.focus({ preventScroll: true });
    settle(false);
  };
  /** Starts the wait to show or hide; asking again for the same does not restart it. */
  const waitFor = (next: boolean): void => {
    if (next === out()) cancelWait();
    else if (timer === undefined && (next || !options.held())) {
      timer = next
        ? window.setTimeout(() => settle(true), SHOW_AFTER_MS)
        : window.setTimeout(hide, HIDE_AFTER_MS);
    }
  };

  const inZone = ({ clientX, clientY }: MouseEvent): boolean => {
    const { body, strip, rail } = options.parts();
    const { left, right, top, bottom } = body.getBoundingClientRect();
    if (clientY < top || clientY > bottom) return false;
    const inwards = side() === "left" ? clientX - left : right - clientX;
    // offsetWidth ignores the transform, so the zone is already whole while the rail slides.
    return inwards >= -BEYOND_EDGE_PX && inwards <= (out() ? rail : strip).offsetWidth;
  };
  const inside = (target: EventTarget | null): boolean => {
    const { strip, rail } = options.parts();
    return target instanceof Node && (strip.contains(target) || rail.contains(target));
  };
  /** Out, and free to hide without a wait. */
  const canHide = (): boolean => out() && !options.held();

  const onPointerMove = (event: PointerEvent): void => {
    if (event.pointerType !== "mouse") return;
    const near = inZone(event);
    mouseAway = !near;
    waitFor(near);
  };
  const onPointerLeave = (event: PointerEvent): void => {
    if (event.pointerType !== "mouse") return;
    mouseAway = true;
    waitFor(false);
  };
  const onPointerDown = (event: PointerEvent): void => {
    if (canHide() && !inside(event.target)) hide();
  };
  const onFocusOut = (event: FocusEvent): void => {
    // No relatedTarget: the window lost the focus, not the rail.
    if (!event.relatedTarget || !canHide()) return;
    if (inside(event.target) && !inside(event.relatedTarget)) settle(false);
  };
  const onKeyDown = (event: KeyboardEvent): void => {
    if (event.key !== "Escape" || !canHide()) return;
    // Back to the strip, unless the user is typing somewhere else.
    if (document.activeElement === document.body) {
      options.parts().strip.focus({ preventScroll: true });
    }
    hide();
  };

  createEffect(() => {
    side();
    if (!active()) return;
    mouseAway = false;
    // An open dialog lives in the rail and would disappear with it.
    setOut(untrack(options.held));
    const listeners = new AbortController();
    // Capture runs before the menu and the dialogs handle the same Escape and release the rail.
    const first = { capture: true, signal: listeners.signal };
    window.addEventListener("pointermove", onPointerMove, first);
    window.addEventListener("pointerdown", onPointerDown, first);
    window.addEventListener("focusout", onFocusOut, first);
    window.addEventListener("keydown", onKeyDown, first);
    document.documentElement.addEventListener(
      "pointerleave", onPointerLeave, { signal: listeners.signal },
    );
    onCleanup(() => {
      listeners.abort();
      settle(false);
    });
  });
  createEffect(on(options.held, (held) => {
    if (held) cancelWait();
    else if (mouseAway) waitFor(false);
  }, { defer: true }));

  /** A click or a touch on the strip. Keys and screen readers click with `detail` 0. */
  const onStripClick = (event: MouseEvent): void => {
    mouseAway = false;
    settle(true);
    if (event.detail === 0) {
      options.parts().rail.querySelector("button")?.focus({ preventScroll: true });
    }
  };

  return { out, onStripClick };
}
