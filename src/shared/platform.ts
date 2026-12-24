/// Runtime environment detection.
/// True when this page may use Tauri IPC: inside a Tauri WebView and not the
/// question board page (#5886), which always talks over the web server's `/ws`,
/// also inside the in-app browser where Tauri IPC is denied for remote pages.
export const isQuestionsPage =
  typeof window !== "undefined" &&
  new URLSearchParams(window.location.search).get("window") === "questions";
export const isTauri =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window && !isQuestionsPage;

export const isBrowser = !isTauri;

/// True when the host OS is Windows, read from the user agent because the
/// webview exposes no direct OS API. Used for platform-specific UI text, e.g.
/// the default-shell hint in src/sidebar/components/SettingsModal.tsx:1931.
export const isWindows =
  typeof navigator !== "undefined" && /Windows/i.test(navigator.userAgent);
