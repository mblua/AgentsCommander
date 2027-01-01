import type { UnlistenFn } from "../transport";
import type {
  ScreenshotOverlayState,
  ScreenshotSelection,
  ScreenshotCaptureResult,
  ScreenshotCaptureFailedEvent,
  ScreenshotHotkeyStatus,
} from "../types";
import type { IpcTransport } from "./ipc-transport";

export const createScreenshotAPI = (transport: IpcTransport) => ({
  getOverlayState: (captureId: string, monitorId: number) =>
    transport.invoke<ScreenshotOverlayState>("screenshot_get_overlay_state", {
      captureId,
      monitorId,
    }),
  confirmSelection: (selection: ScreenshotSelection) =>
    transport.invoke<ScreenshotCaptureResult>("screenshot_confirm_selection", {
      selection,
    }),
  cancel: (captureId: string) =>
    transport.invoke<void>("screenshot_cancel_capture", { captureId }),
  startCapture: () => transport.invoke<void>("screenshot_start_capture"),
  getHotkeyStatus: () =>
    transport.invoke<ScreenshotHotkeyStatus>("screenshot_get_hotkey_status"),
  reloadHotkey: () =>
    transport.invoke<ScreenshotHotkeyStatus>("screenshot_reload_hotkey"),
});

export const createScreenshotEvents = (transport: IpcTransport) => ({
  onScreenshotCaptureSaved: (
    callback: (data: ScreenshotCaptureResult) => void
  ): Promise<UnlistenFn> =>
    transport.listen<ScreenshotCaptureResult>(
      "screenshot_capture_saved",
      callback
    ),

  onScreenshotCaptureFailed: (
    callback: (data: ScreenshotCaptureFailedEvent) => void
  ): Promise<UnlistenFn> =>
    transport.listen<ScreenshotCaptureFailedEvent>(
      "screenshot_capture_failed",
      callback
    ),

  /** Final Wayland hotkey status (after startup and after each Settings save). */
  onScreenshotHotkeyStatusChanged: (
    callback: (status: ScreenshotHotkeyStatus) => void
  ): Promise<UnlistenFn> =>
    transport.listen<ScreenshotHotkeyStatus>(
      "screenshot_hotkey_status_changed",
      callback
    ),
});
