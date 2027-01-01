//! JSON output types of the window info command: `WindowInfoOutput` and, inside it,
//! `WindowSnapshot` and `WindowRect`. Windows only.

use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WindowInfoOutput {
    pub(super) ok: bool,
    pub(super) supported: bool,
    pub(super) expected_title: String,
    pub(super) current_exe: String,
    pub(super) windows: Vec<WindowSnapshot>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WindowSnapshot {
    pub(super) title: String,
    pub(super) pid: u32,
    pub(super) process_path: String,
    pub(super) hwnd: String,
    pub(super) rect: WindowRect,
    pub(super) maximized: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WindowRect {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) right: i32,
    pub(super) bottom: i32,
    pub(super) width: i32,
    pub(super) height: i32,
}
