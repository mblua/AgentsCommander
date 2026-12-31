#[cfg(target_os = "windows")]
pub(crate) const WINDOW_SCREENSHOT_ADVISORY_SOURCE_PIXELS: u64 = 16_777_216;
#[cfg(target_os = "windows")]
pub(crate) const WINDOW_SCREENSHOT_MAX_PNG_BYTES: usize = 16 * 1024 * 1024;

/// Owned admission and active permit pair. Created only after both permits are
/// held, moved into the capture worker, and released together when the
/// worker's native capture and PNG encoding finish. Holding both for the full
/// worker lifetime keeps the limiter bounds intact even when the requesting
/// HTTP client disconnects and the route future is dropped.
#[cfg(any(target_os = "windows", test))]
pub(crate) struct WindowScreenshotLease {
    _admission: tokio::sync::OwnedSemaphorePermit,
    _active: tokio::sync::OwnedSemaphorePermit,
}

#[cfg(any(target_os = "windows", test))]
impl WindowScreenshotLease {
    pub(crate) fn new(
        admission: tokio::sync::OwnedSemaphorePermit,
        active: tokio::sync::OwnedSemaphorePermit,
    ) -> Self {
        Self {
            _admission: admission,
            _active: active,
        }
    }
}
