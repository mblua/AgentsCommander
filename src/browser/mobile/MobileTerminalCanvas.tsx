import { createEffect, createSignal, onCleanup, onMount, type Component } from "solid-js";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  onPtyOutput,
  onPtyResized,
  onTransportConnectionState,
  PtyAPI,
  SessionAPI,
} from "../../shared/ipc";
import type { UnlistenFn } from "../../shared/transport";
import type { PtyOutputEvent } from "../../shared/types";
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

const encoder = new TextEncoder();

/** Dedicated non-resizing xterm.js canvas for mobile browsers (P2: zero pty_resize). */
const MobileTerminalCanvas: Component<MobileTerminalCanvasProps> = (props) => {
  let hostRef!: HTMLDivElement;
  let terminal: Terminal | null = null;
  let activeSessionId: string | null = null;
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

  const attachSession = async (sessionId: string): Promise<void> => {
    if (disposed || !terminal) return;
    const generation = ++attachGeneration;
    activeSessionId = sessionId;
    inputBuffer = "";
    buffering = true;
    bufferedEvents = [];
    bufferedBytes = 0;
    lastAppliedSequence = null;

    try {
      const snap = await PtyAPI.getScreenSnapshot(sessionId);
      if (generation !== attachGeneration || disposed || !terminal) return;

      const size =
        snap?.cols && snap?.rows
          ? { cols: snap.cols, rows: snap.rows }
          : (await PtyAPI.getPtySize(sessionId).catch(() => null)) ?? {
              cols: DEFAULT_COLS,
              rows: DEFAULT_ROWS,
            };
      if (generation !== attachGeneration || disposed || !terminal) return;

      if (size.cols > 0 && size.rows > 0) {
        terminal.resize(size.cols, size.rows);
      }
      terminal.reset();
      if (snap && snap.data.length > 0) {
        terminal.write(new Uint8Array(snap.data));
      }
      flushBuffer(snap ? snap.sequence : null);
    } catch (err) {
      console.warn("[mobile-terminal] snapshot hydration failed:", err);
      if (generation === attachGeneration && !disposed && terminal) {
        terminal.resize(DEFAULT_COLS, DEFAULT_ROWS);
        flushBuffer(null);
      }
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
    unlisteners.push(() => dataDisposable.dispose());

    void Promise.all([
      registerListener(onPtyOutput(handlePtyOutput)),
      registerListener(onPtyResized(handlePtyResized)),
      registerListener(
        onTransportConnectionState((connection) => {
          if (disposed) return;
          if (connection.generation < lastConnectionGeneration) return;
          lastConnectionGeneration = connection.generation;
          if (connection.state === "connected" && activeSessionId) {
            void attachSession(activeSessionId);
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
    void attachSession(sid);
  });

  onCleanup(() => {
    disposed = true;
    attachGeneration += 1;
    activeSessionId = null;
    buffering = false;
    bufferedEvents = [];
    bufferedBytes = 0;
    for (const unlisten of unlisteners) unlisten();
    unlisteners.length = 0;
    terminal?.dispose();
    terminal = null;
  });

  return (
    <div class="mt-canvas-scroll" data-ac-testid="mobile.terminal.canvas">
      <div class="mt-canvas-host" ref={hostRef!} />
    </div>
  );
};

export default MobileTerminalCanvas;
