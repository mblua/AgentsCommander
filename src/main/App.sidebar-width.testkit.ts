import { vi } from "vitest";
import {
  MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT,
  type MainTerminalLayoutObserverAck,
  type MainTerminalLayoutPulseRequest,
  type MainTerminalLayoutPulseResult,
  type MainTerminalLayoutPulseSample,
} from "../shared/types";

export type ManualFrames = {
  flushFrame: () => Promise<boolean>;
  pending: () => number;
  restore: () => void;
};

export function installManualFrames(): ManualFrames {
  const previousRequest = globalThis.requestAnimationFrame;
  const previousCancel = globalThis.cancelAnimationFrame;
  let nextHandle = 1;
  let timestamp = 0;
  const queued = new Map<number, FrameRequestCallback>();

  Object.defineProperty(globalThis, "requestAnimationFrame", {
    configurable: true,
    writable: true,
    value: (callback: FrameRequestCallback) => {
      const handle = nextHandle;
      nextHandle += 1;
      queued.set(handle, callback);
      return handle;
    },
  });
  Object.defineProperty(globalThis, "cancelAnimationFrame", {
    configurable: true,
    writable: true,
    value: (handle: number) => queued.delete(handle),
  });

  return {
    flushFrame: async () => {
      const callbacks = [...queued.values()];
      queued.clear();
      const frameTimestamp = timestamp;
      timestamp += 16;
      for (const callback of callbacks) {
        callback(frameTimestamp);
      }
      await flushPromises();
      return callbacks.length > 0;
    },
    pending: () => queued.size,
    restore: () => {
      queued.clear();
      Object.defineProperty(globalThis, "requestAnimationFrame", {
        configurable: true,
        writable: true,
        value: previousRequest,
      });
      Object.defineProperty(globalThis, "cancelAnimationFrame", {
        configurable: true,
        writable: true,
        value: previousCancel,
      });
    },
  };
}

export function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((next, fail) => {
    resolve = next;
    reject = fail;
  });
  return { promise, resolve, reject };
}

export async function flushPromises(): Promise<void> {
  for (let pass = 0; pass < 8; pass += 1) {
    await Promise.resolve();
  }
}

export function settings() {
  return {
    themeLight: false,
    mainSidebarWidth: 440,
    mainSidebarSide: "right",
    mainResourceMonitorAttached: false,
    mainAlwaysOnTop: false,
  };
}

export function geometry(hostWidth: number, cols: number, rows = 24) {
  return { hostWidth, cols, rows };
}

export function ack(
  epoch: number,
  hostWidth: number,
  cols: number,
  rows = 24,
): MainTerminalLayoutObserverAck {
  return {
    epoch,
    first: geometry(hostWidth, cols, rows),
    second: geometry(hostWidth, cols, rows),
  };
}

export function sample(
  hostWidth: number,
  cols: number,
  observedObserverEpoch: number,
  completedObserverAck: MainTerminalLayoutObserverAck | null,
  rows = 24,
): MainTerminalLayoutPulseSample {
  return {
    hostWidth,
    cols,
    rows,
    observedObserverEpoch,
    completedObserverAck,
  };
}

let nextRequestId = 1;

export function resetRequestIds(): void {
  nextRequestId = 1;
}

export function dispatchPulse(
  sampleNow: () => MainTerminalLayoutPulseSample | null,
  sessionId = "session-a",
  attachGeneration = 1,
) {
  const complete = vi.fn<(result: MainTerminalLayoutPulseResult) => void>();
  const request: MainTerminalLayoutPulseRequest = {
    requestId: nextRequestId,
    sessionId,
    attachGeneration,
    accepted: false,
    sample: sampleNow,
    complete,
  };
  nextRequestId += 1;
  window.dispatchEvent(
    new CustomEvent<MainTerminalLayoutPulseRequest>(
      MAIN_TERMINAL_LAYOUT_PULSE_REQUEST_EVENT,
      { detail: request },
    ),
  );
  return { request, complete };
}
