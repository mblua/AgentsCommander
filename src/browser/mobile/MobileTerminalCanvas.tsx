import { createEffect, createSignal, onCleanup, onMount, type Component } from "solid-js";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  onPtyOutput,
  onPtyResized,
  onTransportConnectionState,
  PtyAPI,
  SessionAPI,
  transport,
} from "../../shared/ipc";
import type { UnlistenFn } from "../../shared/transport";
import type { PtyOutputEvent, PtyScreenSnapshot } from "../../shared/types";
import { updatePromptCapture } from "../../terminal/components/prompt-input-capture";
import { createTerminalOptions } from "../../terminal/components/terminal-options";
import "./styles/mobile-terminal.css";

export interface MobileTerminalCanvasProps {
  sessionId: string;
}

const DEFAULT_COLS = 120;
const DEFAULT_ROWS = 30;
const MAX_BUFFER_BYTES = 2 * 1024 * 1024;
const MOBILE_FONT_SIZE = 11;
const DEFAULT_ROW_HEIGHT = 16;
const PROMPT_FOOTER_SCAN_ROWS = 4;
const TOUCH_SLOP_PX = 6;

const encoder = new TextEncoder();

const drainTerminalWrites = (term: Terminal): Promise<void> =>
  new Promise<void>((resolve) => {
    try { term.write("", resolve); } catch { resolve(); }
  });

function measureRowHeight(host: HTMLElement, rows: number) {
  const screenEl = host.querySelector<HTMLElement>(".xterm-screen");
  const h = screenEl?.getBoundingClientRect().height ?? 0;
  return { rowHeight: h > 0 && rows > 0 ? h / rows : DEFAULT_ROW_HEIGHT, screenEl };
}

function positionViewportOnActivePrompt(
  term: Terminal,
  scrollEl: HTMLDivElement,
  hostEl: HTMLDivElement,
): void {
  term.scrollToBottom();
  const maxOuterScroll = Math.max(0, scrollEl.scrollHeight - scrollEl.clientHeight);
  if (maxOuterScroll === 0) { scrollEl.scrollTop = 0; return; }
  const active = term.buffer?.active;
  if (!active || typeof active.cursorY !== "number" || !Number.isFinite(active.cursorY) || term.rows <= 0) {
    scrollEl.scrollTop = maxOuterScroll;
    return;
  }
  const { rowHeight, screenEl } = measureRowHeight(hostEl, term.rows);
  const screenRect = screenEl?.getBoundingClientRect();
  const contentTop = screenRect && screenRect.height > 0
    ? Math.max(0, screenRect.top - scrollEl.getBoundingClientRect().top + scrollEl.scrollTop)
    : 0;
  const cursorRow = Math.min(Math.max(0, active.cursorY), term.rows - 1);
  let anchorRow = cursorRow;
  if (typeof active.getLine === "function") {
    for (let r = Math.min(term.rows - 1, cursorRow + PROMPT_FOOTER_SCAN_ROWS); r >= cursorRow + 1; r -= 1) {
      if (active.getLine(active.baseY + r)?.translateToString(true).length) { anchorRow = r; break; }
    }
  }
  const targetBottom = contentTop + Math.min(term.rows, anchorRow + 2) * rowHeight;
  const desired = Math.max(
    Math.min(targetBottom - scrollEl.clientHeight, contentTop + cursorRow * rowHeight),
    contentTop + (cursorRow + 1) * rowHeight - scrollEl.clientHeight,
  );
  scrollEl.scrollTop = Math.min(maxOuterScroll, Math.max(0, desired));
}

interface TerminalScrollContext {
  baseY: number;
  viewportY: number;
  rowHeight: number;
  maxOuter: number;
  canScrollInner: boolean;
}

function readTerminalScrollContext(
  term: Terminal,
  hostEl: HTMLDivElement,
  scrollEl: HTMLDivElement,
): TerminalScrollContext {
  const activeBuf = term.buffer?.active;
  const { rowHeight } = measureRowHeight(hostEl, term.rows);
  const maxOuter = Math.max(0, scrollEl.scrollHeight - scrollEl.clientHeight);
  if (activeBuf?.type === "alternate") {
    return { baseY: 0, viewportY: 0, rowHeight, maxOuter, canScrollInner: false };
  }
  const baseY = activeBuf?.baseY ?? 0;
  const viewportY = activeBuf?.viewportY ?? 0;
  return { baseY, viewportY, rowHeight, maxOuter, canScrollInner: baseY > 0 };
}

function scrollTouchUp(
  term: Terminal,
  scrollEl: HTMLDivElement,
  ctx: TerminalScrollContext,
  distance: number,
  pixelRemainder: number,
): number {
  let remaining = distance;
  const outerStep = Math.min(scrollEl.scrollTop, remaining);
  if (outerStep > 0) {
    scrollEl.scrollTop -= outerStep;
    remaining -= outerStep;
  }
  if (remaining <= 0) return pixelRemainder;
  if (!ctx.canScrollInner || ctx.viewportY <= 0) return 0;
  const nextRemainder = Math.min(0, pixelRemainder) - remaining;
  const lines = Math.trunc(-nextRemainder / ctx.rowHeight);
  if (lines <= 0) return nextRemainder;
  const clamped = Math.min(lines, ctx.viewportY);
  term.scrollLines(-clamped);
  return clamped < lines ? 0 : nextRemainder + clamped * ctx.rowHeight;
}

function scrollInnerDown(
  term: Terminal,
  ctx: TerminalScrollContext,
  remaining: number,
  pixelRemainder: number,
): { remaining: number; pixelRemainder: number } {
  const startRemainder = Math.max(0, pixelRemainder);
  const maxLines = ctx.baseY - ctx.viewportY;
  const maxInnerPx = maxLines * ctx.rowHeight;
  if (startRemainder + remaining >= maxInnerPx) {
    term.scrollLines(maxLines);
    return {
      remaining: remaining - Math.max(0, maxInnerPx - startRemainder),
      pixelRemainder: 0,
    };
  }
  const nextRemainder = startRemainder + remaining;
  const lines = Math.trunc(nextRemainder / ctx.rowHeight);
  if (lines <= 0) return { remaining: 0, pixelRemainder: nextRemainder };
  const clamped = Math.min(lines, maxLines);
  term.scrollLines(clamped);
  return { remaining: 0, pixelRemainder: nextRemainder - clamped * ctx.rowHeight };
}

function scrollTouchDown(
  term: Terminal,
  scrollEl: HTMLDivElement,
  ctx: TerminalScrollContext,
  deltaY: number,
  pixelRemainder: number,
): number {
  let remaining = deltaY;
  let nextRemainder = pixelRemainder;
  if (ctx.canScrollInner && ctx.viewportY < ctx.baseY) {
    const stepped = scrollInnerDown(term, ctx, remaining, nextRemainder);
    remaining = stepped.remaining;
    nextRemainder = stepped.pixelRemainder;
  }
  if (remaining > 0 && scrollEl.scrollTop < ctx.maxOuter) {
    scrollEl.scrollTop = Math.min(ctx.maxOuter, scrollEl.scrollTop + remaining);
  }
  return nextRemainder;
}

function shouldResizeTerminal(
  size: { cols: number; rows: number } | null,
  term: Terminal,
): size is { cols: number; rows: number } {
  if (!size || size.cols <= 0 || size.rows <= 0) return false;
  return size.cols !== term.cols || size.rows !== term.rows;
}

function attachTouchScrollBridge(
  scrollEl: HTMLDivElement,
  hostEl: HTMLDivElement,
  getTerminal: () => Terminal | null,
  isDisposed: () => boolean,
): UnlistenFn {
  let active = false, startX = 0, startY = 0, lastY = 0, pixelRemainder = 0;
  let axis: "undecided" | "vertical" | "horizontal" = "undecided";
  const resetGesture = (): void => { active = false; axis = "undecided"; pixelRemainder = 0; };

  const applyVerticalDelta = (term: Terminal, deltaY: number): void => {
    const ctx = readTerminalScrollContext(term, hostEl, scrollEl);
    pixelRemainder = deltaY < 0
      ? scrollTouchUp(term, scrollEl, ctx, -deltaY, pixelRemainder)
      : scrollTouchDown(term, scrollEl, ctx, deltaY, pixelRemainder);
  };

  const onTouchStart = (e: TouchEvent): void => {
    const touch = e.touches.length === 1 ? e.touches[0] : undefined;
    if (!touch) { resetGesture(); return; }
    active = true; axis = "undecided"; pixelRemainder = 0;
    startX = touch.clientX; startY = touch.clientY; lastY = touch.clientY;
  };

  const onTouchMove = (e: TouchEvent): void => {
    const term = getTerminal();
    const touch = active && e.touches.length === 1 && term && !isDisposed() ? e.touches[0] : undefined;
    if (!touch || !term) { resetGesture(); return; }
    if (axis === "undecided") {
      const dx = touch.clientX - startX, dy = touch.clientY - startY;
      if (Math.abs(dx) < TOUCH_SLOP_PX && Math.abs(dy) < TOUCH_SLOP_PX) return;
      if (Math.abs(dx) > Math.abs(dy)) { axis = "horizontal"; return; }
      axis = "vertical";
    }
    if (axis === "horizontal") return;
    if (e.cancelable) e.preventDefault();
    const deltaY = lastY - touch.clientY;
    lastY = touch.clientY;
    if (deltaY !== 0) applyVerticalDelta(term, deltaY);
  };

  scrollEl.addEventListener("touchstart", onTouchStart, { passive: true });
  scrollEl.addEventListener("touchmove", onTouchMove, { passive: false });
  scrollEl.addEventListener("touchend", resetGesture, { passive: true });
  scrollEl.addEventListener("touchcancel", resetGesture, { passive: true });
  return () => {
    scrollEl.removeEventListener("touchstart", onTouchStart);
    scrollEl.removeEventListener("touchmove", onTouchMove);
    scrollEl.removeEventListener("touchend", resetGesture);
    scrollEl.removeEventListener("touchcancel", resetGesture);
  };
}

/** Dedicated non-resizing xterm.js canvas for mobile browsers (P2: zero pty_resize). */
const MobileTerminalCanvas: Component<MobileTerminalCanvasProps> = (props) => {
  let scrollRef!: HTMLDivElement;
  let hostRef!: HTMLDivElement;
  let terminal: Terminal | null = null;
  let activeSessionId: string | null = null;
  let hydratedSessionId: string | null = null;
  let settleRafId: number | null = null;
  let attachGeneration = 0;
  let disposed = false;
  let buffering = false;
  let bufferedEvents: PtyOutputEvent[] = [];
  let bufferedBytes = 0;
  let lastAppliedSequence: number | null = null;
  let inputBuffer = "";
  let lastConnectionGeneration = -1;
  const unlisteners: UnlistenFn[] = [];

  const [listenersReady, setListenersReady] = createSignal(false);

  const flushBuffer = (watermark: number | null): void => {
    const pending = bufferedEvents;
    bufferedEvents = [];
    bufferedBytes = 0;
    buffering = false;
    lastAppliedSequence = watermark;
    if (!terminal || disposed) return;
    for (const event of pending) {
      if (
        watermark !== null &&
        event.sequence !== undefined &&
        event.sequence <= watermark
      ) {
        continue;
      }
      if (event.data.length > 0) {
        terminal.write(new Uint8Array(event.data));
      }
    }
  };

  const handlePtyOutput = (event: PtyOutputEvent): void => {
    if (disposed || !terminal || event.sessionId !== activeSessionId) return;
    if (buffering) {
      if (bufferedBytes + event.data.length <= MAX_BUFFER_BYTES) {
        bufferedEvents.push(event);
        bufferedBytes += event.data.length;
      }
      return;
    }
    if (
      lastAppliedSequence !== null &&
      event.sequence !== undefined &&
      event.sequence <= lastAppliedSequence
    ) {
      return;
    }
    if (event.data.length > 0) {
      terminal.write(new Uint8Array(event.data));
    }
  };

  const handlePtyResized = (event: {
    sessionId: string;
    rows: number;
    cols: number;
  }): void => {
    if (disposed || !terminal || event.sessionId !== activeSessionId) return;
    if (event.cols > 0 && event.rows > 0) {
      terminal.resize(event.cols, event.rows);
    }
  };

  const currentTerminal = (generation: number): Terminal | null =>
    generation === attachGeneration && !disposed ? terminal : null;

  const schedulePostHydrationScroll = (generation: number): void => {
    if (settleRafId !== null) cancelAnimationFrame(settleRafId);
    settleRafId = requestAnimationFrame(() => {
      settleRafId = null;
      const term = currentTerminal(generation);
      if (term && scrollRef) positionViewportOnActivePrompt(term, scrollRef, hostRef);
    });
  };

  const queuePostHydrationSettle = (term: Terminal, generation: number): void => {
    term.write("", () => {
      if (currentTerminal(generation)) schedulePostHydrationScroll(generation);
    });
  };

  const resetSessionForHydration = async (
    generation: number, sessionId: string, cols: number | null, rows: number | null,
  ): Promise<Terminal | null> => {
    const beforeDrain = currentTerminal(generation);
    if (!beforeDrain) return null;
    await drainTerminalWrites(beforeDrain);
    const term = currentTerminal(generation);
    if (!term) return null;
    if (cols !== null && cols > 0 && rows !== null && rows > 0) term.resize(cols, rows);
    term.reset();
    hydratedSessionId = sessionId;
    return term;
  };

  const hydrateWithSnapshot = async (
    generation: number,
    sessionId: string,
    snap: PtyScreenSnapshot,
  ): Promise<void> => {
    const term = await resetSessionForHydration(generation, sessionId, snap.cols, snap.rows);
    if (!term) return;
    if (snap.data.length > 0) term.write(new Uint8Array(snap.data));
    flushBuffer(snap.sequence);
    queuePostHydrationSettle(term, generation);
  };

  const hydrateSameSessionReconnect = async (
    generation: number,
    sessionId: string,
  ): Promise<void> => {
    const size = await PtyAPI.getPtySize(sessionId).catch(() => null);
    const term = currentTerminal(generation);
    if (!term) return;
    if (shouldResizeTerminal(size, term)) term.resize(size.cols, size.rows);
    flushBuffer(null);
  };

  const hydrateFreshSession = async (
    generation: number,
    sessionId: string,
  ): Promise<void> => {
    const size = (await PtyAPI.getPtySize(sessionId).catch(() => null)) ?? {
      cols: DEFAULT_COLS,
      rows: DEFAULT_ROWS,
    };
    const term = await resetSessionForHydration(generation, sessionId, size.cols, size.rows);
    if (!term) return;
    flushBuffer(null);
    queuePostHydrationSettle(term, generation);
  };

  const recoverFromHydrationError = async (
    generation: number,
    sessionId: string,
    isSameSessionReconnect: boolean,
  ): Promise<void> => {
    if (!currentTerminal(generation)) return;
    if (isSameSessionReconnect) {
      flushBuffer(null);
      return;
    }
    const term = await resetSessionForHydration(
      generation,
      sessionId,
      DEFAULT_COLS,
      DEFAULT_ROWS,
    );
    if (term) flushBuffer(null);
  };

  const attachSession = async (
    sessionId: string,
    reason: "session" | "reconnect",
  ): Promise<void> => {
    if (disposed || !terminal) return;
    const generation = ++attachGeneration;
    const isSameSessionReconnect = reason === "reconnect" && hydratedSessionId === sessionId;
    activeSessionId = sessionId;
    inputBuffer = "";
    buffering = true;
    bufferedEvents = [];
    bufferedBytes = 0;
    lastAppliedSequence = null;

    try {
      const snap = await transport.invoke<PtyScreenSnapshot | null>(
        "get_replay_snapshot",
        { sessionId },
      );
      if (!currentTerminal(generation)) return;
      if (snap !== null) {
        await hydrateWithSnapshot(generation, sessionId, snap);
        return;
      }
      if (isSameSessionReconnect) {
        await hydrateSameSessionReconnect(generation, sessionId);
        return;
      }
      await hydrateFreshSession(generation, sessionId);
    } catch (err) {
      console.warn("[mobile-terminal] snapshot hydration failed:", err);
      await recoverFromHydrationError(generation, sessionId, isSameSessionReconnect);
    }
  };

  const registerListener = async (pending: Promise<UnlistenFn>): Promise<void> => {
    try {
      const unlisten = await pending;
      if (disposed) {
        unlisten();
        return;
      }
      unlisteners.push(unlisten);
    } catch (err) {
      if (!disposed) {
        console.warn("[mobile-terminal] listener registration failed:", err);
      }
    }
  };

  onMount(() => {
    const term = new Terminal({
      ...createTerminalOptions(false),
      fontSize: MOBILE_FONT_SIZE,
    });
    terminal = term;
    term.open(hostRef);

    const dataDisposable = term.onData((data) => {
      if (disposed || !activeSessionId) return;
      const sid = activeSessionId;
      void PtyAPI.write(sid, encoder.encode(data)).catch((err) => {
        if (!disposed) console.warn("[mobile-terminal] pty write failed:", err);
      });
      const capture = updatePromptCapture(inputBuffer, data);
      inputBuffer = capture.buffer;
      if (capture.submittedPrompt) {
        void SessionAPI.setLastPrompt(sid, capture.submittedPrompt).catch((err) => {
          if (!disposed) {
            console.warn("[mobile-terminal] setLastPrompt failed:", err);
          }
        });
      }
    });
    unlisteners.push(
      () => dataDisposable.dispose(),
      attachTouchScrollBridge(scrollRef, hostRef, () => terminal, () => disposed),
    );

    void Promise.all([
      registerListener(onPtyOutput(handlePtyOutput)),
      registerListener(onPtyResized(handlePtyResized)),
      registerListener(
        onTransportConnectionState((connection) => {
          if (disposed) return;
          if (connection.generation < lastConnectionGeneration) return;
          lastConnectionGeneration = connection.generation;
          if (connection.state === "connected" && activeSessionId) {
            void attachSession(activeSessionId, "reconnect");
          }
        }),
      ),
    ]).then(() => {
      if (!disposed) {
        setListenersReady(true);
      }
    });
  });

  createEffect(() => {
    const sid = props.sessionId;
    if (!listenersReady() || !sid) return;
    void attachSession(sid, "session");
  });

  onCleanup(() => {
    disposed = true;
    attachGeneration += 1;
    activeSessionId = null;
    hydratedSessionId = null;
    if (settleRafId !== null) { cancelAnimationFrame(settleRafId); settleRafId = null; }
    buffering = false;
    bufferedEvents = [];
    bufferedBytes = 0;
    for (const unlisten of unlisteners) unlisten();
    unlisteners.length = 0;
    terminal?.dispose();
    terminal = null;
  });

  return (
    <div class="mt-canvas-scroll" ref={scrollRef!} data-ac-testid="mobile.terminal.canvas">
      <div class="mt-canvas-host" ref={hostRef!} />
    </div>
  );
};

export default MobileTerminalCanvas;
