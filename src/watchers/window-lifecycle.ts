import type { UnlistenFn } from "../shared/transport";
import type { WindowGeometry } from "../shared/types";

/** Snapshot poll cadence. The snapshot is the ONLY carrier of `truncated`,
 *  `possiblyMissedFrames`, `warmedUp`, `activeWatchers` and `degraded`, and there is no
 *  cross-window settings event to hang a refresh on, so without a poll those five freeze at
 *  their mount values. Cadence copies the Resource Monitor's written precedent
 *  (`ActionBar.tsx:81-87`). */
export const POLL_FOCUSED_MS = 10_000;
export const POLL_UNFOCUSED_MS = 15_000;

/** How long one activity round may take before it is abandoned.
 *
 *  A `finally` on the round is not enough on its own, because a promise that never
 *  settles never reaches `finally` either. This deadline is what turns "never settles" into
 *  "settles as a failure", and every re-arm below depends on it.
 *
 *  8s against a command measured at 13ms in the worst stressed case, so no plausible fan-out
 *  makes it fire on a merely slow round. It sits under POLL_FOCUSED_MS purely as a service
 *  level: a hung round is reported within one period instead of after several. It is NOT
 *  what stops rounds overlapping. Nothing can overlap here at any value, because the chain
 *  arms the next round only once this one has ended. Exported for the invariant test. */
export const POLL_TIMEOUT_MS = 8_000;

/** What the window says when a round is abandoned. Exported so the regression test asserts
 *  the exact string the window paints, rather than a substring that could drift. */
export const POLL_TIMEOUT_MESSAGE =
  "Activity refresh timed out. The list may be out of date; retrying.";

/** How long the whole mount chain may take before what is left of it is abandoned.
 *
 *  Shared across all eight startup awaits, not per await. A per-await deadline on a
 *  sequential chain multiplies, and a backend that has stopped answering makes every
 *  remaining await time out in turn, so eight awaits at one deadline each is the expected
 *  case rather than the pathological one. Expressed as an absolute expiry taken once, so the
 *  worst case from mount to arming is this value plus change rather than eight times it,
 *  under a responsive event loop. It is a service target, not a hard bound: `setTimeout`
 *  gives a minimum delay, and `Date.now()` is wall-clock.
 *
 *  It is NOT a per-call allowance. Step #1 can consume nearly all of it. 10s over eight
 *  sequential operations fires once their TOTAL passes it, i.e. an average above 1250ms if
 *  the eight account for the whole elapsed budget. It exceeds POLL_TIMEOUT_MS because eight
 *  calls need more than the one call a poll round makes, and it does not exceed
 *  POLL_FOCUSED_MS because a window that is not polling by the time its first period would
 *  have elapsed has stopped being a live view. Exported for the invariant test. */
export const MOUNT_TIMEOUT_MS = 10_000;

/** What `withDeadline` rejects with when the mount budget runs out. Logged, never painted:
 *  the per-step context is in the log prefix and the user-facing statement is
 *  STARTUP_DEGRADED_MESSAGE. */
export const MOUNT_TIMEOUT_MESSAGE = "The window did not finish starting up in time.";

/** What the window says when any startup step did not complete. Persistent, because the
 *  window cannot tell which of the losses will repair themselves and which will not, and
 *  reopening is the only reliable retry. Exported so the regression test asserts the exact
 *  string the window paints. */
export const STARTUP_DEGRADED_MESSAGE =
  "This window did not finish starting up, so some updates may be missing. Close it and open it again to retry.";

/**
 * Physical device pixels to the logical ones the window builder takes.
 *
 * `outerPosition()` and `innerSize()` answer in `Physical*`, while `WebviewWindowBuilder`'s
 * `position` and `inner_size` are documented as logical, so persisting what was read would
 * multiply the rect by the scale factor on every save-and-reopen cycle: at 150% DPI a
 * 1470-wide window reopens 2205 wide, then 3307, and walks off the screen. Rounded because
 * `WindowGeometry` is integral on both sides of the IPC and a half pixel means nothing here.
 *
 * Exported for the conversion test: it is pure arithmetic and the defect it fixes is
 * invisible at a scale factor of 1, which is the only one a headless run ever has.
 */
export function logicalGeometry(
  physical: WindowGeometry,
  scaleFactor: number
): WindowGeometry {
  // A zero or absent factor would turn every coordinate into Infinity or NaN. Treating an
  // impossible factor as 1 keeps the previous rect rather than persisting nonsense.
  const factor = scaleFactor > 0 ? scaleFactor : 1;
  return {
    x: Math.round(physical.x / factor),
    y: Math.round(physical.y / factor),
    width: Math.round(physical.width / factor),
    height: Math.round(physical.height / factor),
  };
}

/**
 * Register a set of listeners as one unit, and hand back a single release for all of them.
 *
 * Registering them one at a time with each unlisten in its own local is what leaks: a later
 * registration that REJECTS leaves the earlier one alive and unreachable, attached to a
 * window that is on its way out, because nothing ever puts it where the cleanup can see it.
 * Here everything that succeeded is held in one place and the `finally` releases it on every
 * path that does not hand it over -- a rejection, or the window closing on any await.
 *
 * `null` means the set was released rather than handed over, so the caller owns nothing.
 * Exported for its own test: the failure it exists for needs a registration that rejects,
 * which no real Tauri window produces on demand.
 */
export async function registerAll(
  registrations: readonly (() => Promise<UnlistenFn>)[],
  isDisposed: () => boolean
): Promise<(() => void) | null> {
  const registered: UnlistenFn[] = [];
  const release = () => {
    for (const unlisten of registered.splice(0)) unlisten();
  };
  let handedOver = false;
  try {
    for (const registration of registrations) {
      if (isDisposed()) return null;
      registered.push(await registration());
    }
    // Checked again after the last await, which the loop's own guard never reaches.
    if (isDisposed()) return null;
    handedOver = true;
    return release;
  } finally {
    if (!handedOver) release();
  }
}

/**
 * Resolve with `work`, or reject with `message` once `ms` have elapsed, whichever is first.
 *
 * The rejection is the whole point. `work` is a Tauri `invoke`, nothing can cancel it, and a
 * lost reply leaves it pending forever; the stall was that promise taking the only re-arm of the
 * poll down with it. Racing does not stop the call, it stops the WAIT, which is what every
 * `finally` downstream needs in order to run at all.
 *
 * `Promise.race` keeps a handler attached to `work`, so a late rejection of an abandoned call
 * is absorbed here instead of escaping as an unhandled one. The timer is cleared on both
 * paths, so a healthy round leaves nothing armed.
 *
 * Exported for its own test: the failure it exists for needs a promise that never settles,
 * which no real IPC call produces on demand.
 */
export function withDeadline<T>(
  work: Promise<T>,
  ms: number,
  message: string
): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const deadline = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(message)), ms);
  });
  return Promise.race([work, deadline]).finally(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
}
