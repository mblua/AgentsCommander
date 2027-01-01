import type { UnlistenFn } from "../transport";
import type { IpcTransport } from "./ipc-transport";

// Embedded web browser over the central pane. Bounds are physical
// pixels relative to the main window client area.
export interface WebBrowserBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface WebBrowserSnapshot {
  url: string;
  title: string;
  loading: boolean;
  visible: boolean;
}

export const createWebBrowserAPI = (transport: IpcTransport) => ({
  show: (bounds: WebBrowserBounds) =>
    transport.invoke<WebBrowserSnapshot>("web_browser_show", { bounds }),
  hide: () => transport.invoke<WebBrowserSnapshot>("web_browser_hide"),
  navigate: (url: string) =>
    transport.invoke<WebBrowserSnapshot>("web_browser_navigate", { url }),
  go: (delta: -1 | 1) => transport.invoke<void>("web_browser_go", { delta }),
  reload: () => transport.invoke<WebBrowserSnapshot>("web_browser_reload"),
  snapshot: () => transport.invoke<WebBrowserSnapshot>("web_browser_snapshot"),
});

export const createWebBrowserEvents = (transport: IpcTransport) => ({
  onWebBrowserState: (
    callback: (snapshot: WebBrowserSnapshot) => void
  ): Promise<UnlistenFn> =>
    transport.listen<WebBrowserSnapshot>("web_browser_state", callback),

  onWebBrowserOpenRequested: (
    callback: (snapshot: WebBrowserSnapshot) => void
  ): Promise<UnlistenFn> =>
    transport.listen<WebBrowserSnapshot>("web_browser_open_requested", callback),
});
