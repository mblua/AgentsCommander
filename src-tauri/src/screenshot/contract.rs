//! Shared screenshot data, runtime state and host interfaces.

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use chrono::Utc;
use serde::{Deserialize, Serialize};
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use tauri_plugin_global_shortcut::Shortcut;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use uuid::Uuid;

#[cfg(target_os = "linux")]
use super::native::linux_display::DisplayEnvSnapshot;
#[cfg(target_os = "linux")]
use super::native::portal::HostRegistration;
#[cfg(target_os = "linux")]
use super::native::wayland_shortcut::WaylandPortalState;

/// Short-lived capture lifecycle, guarded by an async mutex. `Starting` is
/// reserved under the lock before the (synchronous, off-thread) desktop capture
/// so two rapid hotkey presses cannot both enter monitor capture.
pub type ScreenshotCaptureState = Arc<tokio::sync::Mutex<ScreenshotCaptureLifecycle>>;

/// Global-hotkey registration runtime (configured string, registration result,
/// and on Windows the currently-registered `Shortcut`). A plain `std::sync::Mutex`
/// because no work is held across an await point while it is locked.
pub type ScreenshotHotkeyState = Arc<std::sync::Mutex<ScreenshotHotkeyRuntime>>;

/// Frozen monitor image plus metadata handed to one overlay window so it can
/// render the selection UI and map pointer coordinates to physical image pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotOverlayState {
    pub capture_id: String,
    pub monitor_id: u32,
    pub monitor_x: i32,
    pub monitor_y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub image_data_url: String,
    pub session_id: String,
    pub session_name: String,
    pub target_directory: String,
}

/// Physical, monitor-local crop rectangle sent from the overlay on mouse release.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotSelection {
    pub capture_id: String,
    pub monitor_id: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Success payload for `screenshot_capture_saved` and the confirm command.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotCaptureResult {
    pub path: String,
    pub session_id: String,
    pub session_name: String,
}

/// Failure payload for the `screenshot_capture_failed` event.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotCaptureEvent {
    pub message: String,
}

/// Typed screenshot notifications, delivered by the native event adapter.
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub trait ScreenshotEvents {
    fn capture_saved(&self, result: ScreenshotCaptureResult);
    fn capture_failed(&self, event: ScreenshotCaptureEvent);
    /// A Wayland registration reached its final status (the X11, Windows and macOS
    /// paths decide synchronously and do not emit this).
    #[cfg(target_os = "linux")]
    fn hotkey_status_changed(&self, status: ScreenshotHotkeyStatus);
}

pub trait ScreenshotHotkeyOwner {
    fn hotkey_state(&self) -> ScreenshotHotkeyState;
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub trait ShortcutRegistrar {
    fn is_registered(&self, shortcut: tauri_plugin_global_shortcut::Shortcut) -> bool;
    fn register(&self, shortcut: tauri_plugin_global_shortcut::Shortcut) -> Result<(), String>;
    fn unregister(&self, shortcut: tauri_plugin_global_shortcut::Shortcut) -> Result<(), String>;
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub trait ScreenshotHost:
    ScreenshotHotkeyOwner + ScreenshotEvents + Clone + Send + Sync + 'static
{
    fn capture_state(&self) -> ScreenshotCaptureState;
    fn selection(&self) -> crate::session::selection::SelectionCoordinator;
    fn sessions(&self) -> Arc<tokio::sync::RwLock<crate::session::manager::SessionManager>>;
    fn available_monitors(&self) -> Vec<MonitorGeometry>;
    fn with_shortcuts<T, F: FnOnce(&dyn ShortcutRegistrar) -> T>(&self, callback: F) -> T;
    #[cfg(target_os = "linux")]
    fn display_snapshot(&self) -> DisplayEnvSnapshot;
    fn open_overlay(&self, spec: &OverlayWindowSpec) -> Result<(), String>;
    fn destroy_capture_overlays(&self, capture_id: uuid::Uuid) -> usize;
    fn copy_path_preferred(&self) -> impl std::future::Future<Output = bool> + Send;
    fn copy_path(&self, path: String) -> Result<(), String>;
    fn copy_image(&self, path: String) -> Result<(), String>;
    fn focus_capture_failure(&self);
    fn spawn_background(
        &self,
        future: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>,
    );
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub struct OverlayWindowSpec {
    pub(crate) label: String,
    pub(crate) url: String,
    pub(crate) logical_width: f64,
    pub(crate) logical_height: f64,
    pub(crate) logical_x: f64,
    pub(crate) logical_y: f64,
    pub(crate) frame: PlacementFrame,
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) resizable: bool,
    pub(crate) fullscreen: bool,
}

/// Where an overlay window goes. `frame` names the coordinate space `x`, `y`,
/// `width` and `height` are expressed in.
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) struct OverlayPlacement {
    pub(crate) label: String,
    pub(crate) monitor_id: u32,
    /// Physical pixels on `PlacementFrame::Physical`, logical points on
    /// `PlacementFrame::Logical`.
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale_factor: f64,
    pub(crate) frame: PlacementFrame,
}

/// A monitor as either source can describe it. `scale` is that source's own
/// scale factor.
///
/// The rule this type exists to enforce: **tao owns the screen
/// coordinate space** — every value handed to Tauri is derived from
/// `tauri::Monitor` alone — and **xcap owns pixels** — the captured bitmap stays
/// the sole authority for the crop. The xcap scale factor is used for exactly
/// one thing: converting the bitmap size to points, so that an xcap monitor can
/// be compared to a tao monitor. The two scales disagree on macOS and the
/// disagreement is not reconcilable by a factor: xcap reports
/// `pixel_width / CGDisplayBounds.width` (1.714 in "More Space") while tao
/// reports `backingScaleFactor` (2.0) for the same display. Points are the only
/// frame in which both describe the monitor exactly.
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorGeometry {
    pub(crate) name: Option<String>,
    /// The source's own frame: physical pixels for tao, points for xcap on macOS.
    pub(crate) position: (i32, i32),
    /// tao: the physical monitor size. xcap: the captured bitmap, always pixels.
    pub(crate) size: (u32, u32),
    pub(crate) scale: f64,
}

/// The coordinate frame overlay geometry is expressed in. macOS must use
/// `Logical`: its two sources disagree on the physical scale, so points are the
/// only frame where `tauri::Monitor` describes the monitor exactly. Windows and
/// Linux keep `Physical`, where the two sources agree.
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlacementFrame {
    Physical,
    Logical,
}

/// Hotkey registration status exposed to the frontend. Never carries the
/// internal `Shortcut`; commands clone this out of `ScreenshotHotkeyRuntime`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotHotkeyStatus {
    pub configured: String,
    pub registered: bool,
    pub error: Option<String>,
}

impl Default for ScreenshotHotkeyStatus {
    fn default() -> Self {
        Self {
            // Mirrors `settings::default_screenshot_capture_hotkey`; overwritten by
            // the first `register_configured_hotkey` call at startup.
            configured: "Ctrl+Q".to_string(),
            registered: false,
            error: None,
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
/// Capture lifecycle. `Starting` is the gate that blocks concurrent hotkey
/// starts; it is reserved under the mutex before desktop capture and atomically
/// replaced by `Active` only if the same capture id is still pending. `Finishing`
/// is the teardown gate: `confirm_selection` holds it (instead of dropping
/// straight to `Idle`) while it saves the PNG and destroys overlays, so a second
/// hotkey press cannot start a capture that photographs the still-visible
/// overlays. The `Uuid` is the finishing capture's id, so the final reset to
/// `Idle` never clobbers a state another path already changed.
pub enum ScreenshotCaptureLifecycle {
    Idle,
    Starting(ScreenshotCaptureStarting),
    Active(ActiveScreenshotCapture),
    Finishing(Uuid),
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub struct ScreenshotCaptureStarting {
    pub id: Uuid,
    pub target_session_id: Uuid,
    pub target_session_name: String,
    pub target_directory: PathBuf,
    pub created_at: chrono::DateTime<Utc>,
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub struct ActiveScreenshotCapture {
    pub id: Uuid,
    pub target_session_id: Uuid,
    pub target_session_name: String,
    pub target_directory: PathBuf,
    pub monitors: Vec<CapturedMonitor>,
    pub overlay_labels: Vec<String>,
    pub created_at: chrono::DateTime<Utc>,
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub struct CapturedMonitor {
    /// Per-capture loop index (0..n). Stable key between capture storage and the
    /// overlay's `getOverlayState`/selection, independent of OS monitor ids.
    pub monitor_id: u32,
    /// xcap monitor name, kept for placement matching and diagnostics.
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub image: image::RgbaImage,
    pub preview_data_url: String,
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
/// Global-hotkey runtime. `registered_shortcut` is the plugin handle held so a
/// settings change can unregister the previous key before/after registering the
/// new one. Commands never expose it; they clone `status`. `Default` yields the
/// default status (see `ScreenshotHotkeyStatus::default`) and no registration.
#[derive(Default)]
pub struct ScreenshotHotkeyRuntime {
    pub status: ScreenshotHotkeyStatus,
    pub registered_shortcut: Option<Shortcut>,
    /// Result of the one portal host registration of this process (ashpd's shared
    /// D-Bus connection accepts one app id, before any other portal call on it).
    #[cfg(target_os = "linux")]
    pub(crate) portal_host: std::sync::Arc<HostRegistration>,
    /// Bumped by every Wayland registration request; only the latest one may write
    /// the status or (P04) bindings.lua.
    #[cfg(target_os = "linux")]
    pub wayland_generation: u64,
    /// Serializes Wayland registrations end to end (portal bind + P04 Hyprland apply +
    /// status write). tokio mutex: held across awaits.
    #[cfg(target_os = "linux")]
    pub wayland: std::sync::Arc<tokio::sync::Mutex<WaylandPortalState>>,
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
/// The non-Windows lifecycle can never leave `Idle`, but the variant must exist
/// so the `ScreenshotCaptureState` alias and `lib.rs` (`...::Idle`) compile.
pub enum ScreenshotCaptureLifecycle {
    Idle,
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
/// Mirror of the Windows runtime without the native `Shortcut` handle.
#[derive(Default)]
pub struct ScreenshotHotkeyRuntime {
    pub status: ScreenshotHotkeyStatus,
}
