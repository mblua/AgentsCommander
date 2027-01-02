//! Named wrappers for process environment variable reads.
//! Each function wraps `std::env` lookups (for example `AGENTSCOMMANDER_ROOT`, `CODEX_HOME`,
//! `RUST_LOG`, Wayland and Hyprland variables) under a descriptive name.
//! It holds no state and never sets or removes environment variables.

pub(crate) fn test_window_placement() -> Option<String> {
    std::env::var("AC_TEST_WINDOW_PLACEMENT").ok()
}

pub(crate) fn machine_output_string() -> Result<String, std::env::VarError> {
    std::env::var("AC_MACHINE_OUTPUT")
}

pub(crate) fn machine_output_os() -> Option<std::ffi::OsString> {
    std::env::var_os("AC_MACHINE_OUTPUT")
}

pub(crate) fn harness_root() -> Result<String, std::env::VarError> {
    std::env::var("AGENTSCOMMANDER_ROOT")
}

pub(crate) fn role_experiment_fake_executor() -> Result<String, std::env::VarError> {
    std::env::var("AGENTSCOMMANDER_ROLE_EXPERIMENT_TEST_FAKE_EXECUTOR")
}

pub(crate) fn terminal_snapshot_stage_file() -> Result<String, std::env::VarError> {
    std::env::var("AC_TERMINAL_SNAPSHOT_STAGE_FILE")
}

pub(crate) fn ui_automation_enable(key: &str) -> Result<String, std::env::VarError> {
    std::env::var(key)
}

pub(crate) fn container_credential_override(key: &str) -> Result<String, std::env::VarError> {
    std::env::var(key)
}

pub(crate) fn container_image() -> Result<String, std::env::VarError> {
    std::env::var("AGENTSCOMMANDER_CONTAINER_IMAGE")
}

pub(crate) fn rust_log() -> Result<String, std::env::VarError> {
    std::env::var("RUST_LOG")
}

#[cfg(target_os = "linux")]
pub(crate) fn xdg_runtime_dir() -> Option<std::ffi::OsString> {
    std::env::var_os("XDG_RUNTIME_DIR")
}

#[cfg(target_os = "linux")]
pub(crate) fn xdg_session_type() -> Result<String, std::env::VarError> {
    std::env::var("XDG_SESSION_TYPE")
}

#[cfg(target_os = "linux")]
pub(crate) fn wayland_display() -> Result<String, std::env::VarError> {
    std::env::var("WAYLAND_DISPLAY")
}

#[cfg(target_os = "linux")]
pub(crate) fn wayland_socket() -> Result<String, std::env::VarError> {
    std::env::var("WAYLAND_SOCKET")
}

/// Set only inside a Hyprland session; empty counts as unset.
#[cfg(target_os = "linux")]
pub(crate) fn hyprland_instance_signature() -> Option<std::ffi::OsString> {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").filter(|v| !v.is_empty())
}

/// `XDG_CONFIG_HOME`, else `$HOME/.config`; empty values count as unset.
#[cfg(target_os = "linux")]
pub(crate) fn hypr_config_home() -> Option<std::path::PathBuf> {
    let non_empty = |key| std::env::var_os(key).filter(|v| !v.is_empty());
    non_empty("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| non_empty("HOME").map(|home| std::path::Path::new(&home).join(".config")))
}

#[cfg(windows)]
pub(crate) fn inherited_path() -> Option<std::ffi::OsString> {
    std::env::var_os("PATH")
}

/// `MISE_DATA_DIR`; empty counts as unset.
pub(crate) fn mise_data_dir() -> Option<std::ffi::OsString> {
    std::env::var_os("MISE_DATA_DIR").filter(|v| !v.is_empty())
}

/// Set by the `AppImage` runtime; empty counts as set (any value means `AppImage`).
pub(crate) fn in_appimage() -> bool {
    std::env::var_os("APPIMAGE").is_some()
}

pub(crate) fn codex_home() -> Result<String, std::env::VarError> {
    std::env::var("CODEX_HOME")
}

pub(crate) fn spawn_diagnostic_value(key: &str) -> Result<String, std::env::VarError> {
    std::env::var(key)
}

/// Reads a named environment value for resume-wrapper reference expansion.
/// Performs a fresh lookup and preserves absent and non-Unicode errors.
pub(crate) fn resume_expansion_value(name: &str) -> Result<String, std::env::VarError> {
    std::env::var(name)
}

#[cfg(target_os = "linux")]
pub(crate) fn response_close_services() -> Result<String, std::env::VarError> {
    std::env::var("AC_RESPONSE_CLOSE_SERVICES")
}

#[cfg(test)]
mod tests;
