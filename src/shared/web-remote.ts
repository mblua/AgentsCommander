import * as ipc from "./ipc";
import type { Transport } from "./transport";

export type WebRemoteTailscaleState =
  | "serveActive"
  | "directReachable"
  | "needsServe"
  | "unavailable";

export interface WebRemoteAccessInfo {
  displayUrl: string;
  tailscaleState: WebRemoteTailscaleState;
  serveCommand: string | null;
  serveRequiresLoopbackBind: boolean;
  bind: string;
  port: number;
}

export interface WebRemoteTelegramSendResult {
  sent: number;
  failed: number;
  skipped: number;
}

export interface WebRemoteClient {
  getAccessInfo: () => Promise<WebRemoteAccessInfo>;
  open: () => Promise<void>;
  copyUrl: () => Promise<void>;
  sendUrlToTelegram: () => Promise<WebRemoteTelegramSendResult>;
}

type Invoker = Pick<Transport, "invoke">;

const ALL_INTERFACES = "0.0.0.0";
const LOCALHOST = "127.0.0.1";

function localBrowserHost(bind: string): string {
  if (bind === ALL_INTERFACES) return LOCALHOST;

  const bracketed = bind.startsWith("[") && bind.endsWith("]");
  const inner = bracketed ? bind.slice(1, -1) : bind;

  if (inner.includes(":") && /^[0-9A-Fa-f:.]+$/.test(inner)) {
    try {
      if (new URL(`http://[${inner}]/`).hostname === "[::]") {
        return "[::1]";
      }
      return `[${inner}]`;
    } catch {
      // Preserve the existing fallback for invalid or non-IP values.
    }
  }

  if (bracketed) return bind;
  return bind.includes(":") ? `[${bind}]` : bind;
}

export function localBrowserUrl(bind: string, port: number): string {
  return `http://${localBrowserHost(bind)}:${port}`;
}

function resolveDefaultTransport(): Invoker | undefined {
  try {
    return "transport" in ipc ? ipc.transport : undefined;
  } catch {
    return undefined;
  }
}

function unavailable(): Promise<never> {
  return Promise.reject(new Error("Transport unavailable"));
}

export function createWebRemoteAPI(source?: Invoker): WebRemoteClient {
  return {
    getAccessInfo: () =>
      source
        ? source.invoke<WebRemoteAccessInfo>("get_web_remote_access_info")
        : unavailable(),
    open: () => (source ? source.invoke<void>("open_web_remote") : unavailable()),
    copyUrl: () =>
      source ? source.invoke<void>("copy_web_remote_url") : unavailable(),
    sendUrlToTelegram: () =>
      source
        ? source.invoke<WebRemoteTelegramSendResult>(
            "send_web_remote_url_to_telegram",
          )
        : unavailable(),
  };
}

export const WebRemoteAPI: WebRemoteClient = {
  getAccessInfo: () =>
    createWebRemoteAPI(resolveDefaultTransport()).getAccessInfo(),
  open: () => createWebRemoteAPI(resolveDefaultTransport()).open(),
  copyUrl: () => createWebRemoteAPI(resolveDefaultTransport()).copyUrl(),
  sendUrlToTelegram: () =>
    createWebRemoteAPI(resolveDefaultTransport()).sendUrlToTelegram(),
};
