//! Active-agent screenshot capture.
//!
//! Native, Greenshot-style screenshot flow: a global hotkey freezes the desktop,
//! the user drags a rectangle on a per-monitor overlay, and the crop is saved as
//! a PNG into the owning WG replica root of the session currently selected in
//! `AgentsCommander`, with the PNG image (or, if set, its absolute path) copied to the clipboard.
//!
//! Module layout (see plan `_plans/714-active-agent-screenshot-capture.md`):
//! - `contract` defines IPC types, runtime state and host interfaces.
//! - This module re-exports those types and the screenshot hotkey parser.
//! - `native` (Windows, Linux/X11 and macOS) owns the native runtime: `xcap`
//!   capture, `image` crop/encode, clipboard, global shortcut, overlay windows,
//!   and the capture lifecycle. Only its window-capture region stays Windows-only.
//! - `unsupported` is the every-other-target stub: same public surface, no
//!   native screenshot crates, every capture path reports an unsupported status.
//!
//! Callers use `crate::screenshot` on every target. The platform selects
//! the runtime definitions in `contract` and the matching implementation.
//!
//! The `any(target_os = "windows", target_os = "linux", target_os = "macos")`
//! predicate is duplicated in `Cargo.toml` (the target dependency tables), in
//! `lib.rs` (the plugin cfg) and in `session/selection.rs` (the test-only
//! helpers); they must agree.

#[cfg(all(
    test,
    any(target_os = "windows", target_os = "linux", target_os = "macos")
))]
use std::sync::Arc;

mod contract;
#[cfg(any(target_os = "windows", test))]
pub(crate) mod window_budget;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) use contract::PlacementFrame;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub use contract::{
    ActiveScreenshotCapture, CapturedMonitor, MonitorGeometry, OverlayWindowSpec,
    ScreenshotCaptureStarting, ScreenshotEvents, ScreenshotHost, ShortcutRegistrar,
};
pub use contract::{
    ScreenshotCaptureEvent, ScreenshotCaptureLifecycle, ScreenshotCaptureResult,
    ScreenshotCaptureState, ScreenshotHotkeyOwner, ScreenshotHotkeyRuntime, ScreenshotHotkeyState,
    ScreenshotHotkeyStatus, ScreenshotOverlayState, ScreenshotSelection,
};

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
mod native;
#[cfg(target_os = "macos")]
pub use native::MACOS_SCREEN_RECORDING_REQUIRED;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub use native::{
    begin_capture, begin_capture_from_hotkey, cancel_capture, clear_capture_and_destroy_overlays,
    confirm_selection, handle_overlay_window_destroyed, overlay_state, register_configured_hotkey,
    BeginOutcome,
};
#[cfg(target_os = "windows")]
pub(crate) use native::{capture_window_png, parse_window_id, WindowScreenshotCaptureError};
#[cfg(target_os = "linux")]
pub use native::{
    classify_display_server, display_env_snapshot, DisplayEnvSnapshot, LinuxDisplayServer,
    WAYLAND_UNSUPPORTED,
};

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
mod unsupported;
#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub use unsupported::{
    begin_capture, begin_capture_from_hotkey, cancel_capture, clear_capture_and_destroy_overlays,
    confirm_selection, handle_overlay_window_destroyed, overlay_state, register_configured_hotkey,
};

pub use crate::screenshot_hotkey::{parse_screenshot_hotkey, HotkeyModifier, ParsedHotkey};

#[cfg(test)]
mod tests;
