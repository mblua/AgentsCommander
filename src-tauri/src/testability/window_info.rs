//! Window info command: `WindowInfoArgs` and `execute`, which prints app window details
//! as JSON. On Windows the lookup is in `windows_impl` and the printed types in `output`.
//! On other platforms `execute` prints `supported: false` instead.

use clap::Args;

#[derive(Debug, Args)]
pub struct WindowInfoArgs {}

#[cfg(target_os = "windows")]
pub fn execute(_args: WindowInfoArgs) -> i32 {
    match windows_impl::collect_window_info() {
        Ok(output) => {
            crate::cli_println!(
                "{}",
                serde_json::to_string(&output)
                    .unwrap_or_else(|_| { "{\"supported\":true,\"windows\":[]}".to_string() })
            );
            0
        }
        Err(e) => {
            eprintln!(
                "{}",
                serde_json::json!({
                    "supported": true,
                    "ok": false,
                    "error": "window_info_failed",
                    "message": e,
                })
            );
            1
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn execute(_args: WindowInfoArgs) -> i32 {
    crate::cli_println!(
        "{}",
        serde_json::json!({
            "supported": false,
            "error": "window_info_unsupported_on_platform",
        })
    );
    1
}

#[cfg(target_os = "windows")]
mod output;
#[cfg(target_os = "windows")]
mod windows_impl;
