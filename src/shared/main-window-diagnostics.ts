import { emit } from "@tauri-apps/api/event";

type ShowAlias = "focusMain" | "ensureTerminal";
type Diagnostic =
  | { caller: "Titlebar"; action: "minimize" | "maximize" | "unmaximize" | "close" }
  | { caller: "WindowErrorBoundary"; action: "destroy" }
  | { caller: `WindowAPI.${ShowAlias}`; action: "show" }
  | { caller: "MainPage"; action: "pagehide" | "visibilitychange"; state: DocumentVisibilityState };

// Use the event plugin directly. An app invoke would reset the IPC silence clock.
export function noteMainWindow(label: string, diagnostic: Diagnostic): void {
  if (label !== "main") return;
  try {
    void emit("main-window-diagnostic", {
      label, atMs: Date.now(), ...diagnostic,
    }).catch(() => {});
  } catch {
    // Even a synchronous bridge failure must leave the window operation untouched.
  }
}

export function noteShow(alias: ShowAlias): void {
  noteMainWindow("main", { caller: `WindowAPI.${alias}`, action: "show" });
}

let disposePageListeners: (() => void) | undefined;

export function installMainPageDiagnostics(): (() => void) | undefined {
  const host = window as Window & {
    __TAURI_INTERNALS__?: { metadata?: { currentWebview?: { label: string } } };
  };
  if (host.__TAURI_INTERNALS__?.metadata?.currentWebview?.label !== "main") return;
  if (disposePageListeners) return disposePageListeners;

  const pagehide = () => noteMainWindow("main", {
    caller: "MainPage", action: "pagehide", state: document.visibilityState,
  });
  const visibilitychange = () => noteMainWindow("main", {
    caller: "MainPage", action: "visibilitychange", state: document.visibilityState,
  });
  window.addEventListener("pagehide", pagehide);
  document.addEventListener("visibilitychange", visibilitychange);
  const dispose = () => {
    if (disposePageListeners !== dispose) return;
    window.removeEventListener("pagehide", pagehide);
    document.removeEventListener("visibilitychange", visibilitychange);
    disposePageListeners = undefined;
  };
  disposePageListeners = dispose;
  return dispose;
}
