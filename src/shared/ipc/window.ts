import { noteShow } from "../main-window-diagnostics";
import { isTauri } from "../platform";
import type { MainWindowDisplayState, WindowGeometry } from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createWindowAPI = (transport: IpcTransport) => ({
  detach: (sessionId: string) =>
    transport.invoke<string>("detach_terminal", { sessionId }),
  attach: (sessionId: string) =>
    transport.invoke<void>("attach_terminal", { sessionId }),
  listDetached: () =>
    transport.invoke<string[]>("list_detached_sessions"),
  setDetachedGeometry: (sessionId: string, geometry: WindowGeometry) =>
    transport.invoke<void>("set_detached_geometry", { sessionId, geometry }),

  /** The narrow owner of the main window's placement pair (`mainGeometry`
   *  + `mainWindowDisplayState`). Never write placement through a whole-settings
   *  `SettingsAPI.update`: a stale whole-object caller must not clobber the disk
   *  truth, and the narrow command returns the stable overlay-pin rejection. */
  setMainWindowPlacement: (
    geometry: WindowGeometry,
    displayState: MainWindowDisplayState,
  ) =>
    transport.invoke<void>("set_main_window_placement", { geometry, displayState }),

  openInExplorer: (path: string) =>
    transport.invoke<void>("open_in_explorer", { path }),
  focusMain: () => {
    if (isTauri) noteShow("focusMain");
    return transport.invoke<void>("focus_main_window"); },
  /** @deprecated use focusMain(); back-compat alias, drop at v0.9 */
  ensureTerminal: () => {
    if (isTauri) noteShow("ensureTerminal");
    return transport.invoke<void>("focus_main_window"); },

  openExternal: (url: string) =>
    transport.invoke<void>("open_external_url", { url }),

  openResourceMonitor: () =>
    transport.invoke<void>("open_resource_monitor_window"),

  dockResourceMonitor: () =>
    transport.invoke<void>("dock_resource_monitor_window"),

  /** Open the watcher activity window, or focus it and re-scope it to this session.
   *  Tauri-only: the web client has no such window and this command has no no-op arm there,
   *  so callers gate on `isTauri`. */
  openWatchers: (sessionId: string) =>
    transport.invoke<void>("open_watchers_window", { sessionId }),

  /**
   * The durable half of the scope handover: what `open_watchers_window` last asked
   * for, whether or not a listener existed at the time.
   *
   * The window label exists the moment the builder returns, while the JavaScript listener
   * exists only after the bundle loads, Solid mounts and the subscription completes a round
   * trip. Tauri queues nothing for a listener that does not exist yet and the emit returns
   * `Ok` either way, so a second open during the load would drop the user's order in silence.
   * The window therefore subscribes first and then pulls this, exactly as it does for
   * matches. `null` means nothing has been requested yet.
   */
  getWatchersScope: () =>
    transport.invoke<string | null>("get_watchers_scope"),

  /** Persist the watcher window's geometry through a dedicated one-field command
   *  rather than `initWindowGeometry`, whose read-modify-write of the whole AppSettings
   *  races the Settings save that edits the watcher map. */
  setWatchersGeometry: (geometry: WindowGeometry) =>
    transport.invoke<void>("set_watchers_geometry", { geometry }),
});
