use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticError {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meaning: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BlockerProcess {
    pub pid: u32,
    /// Executable file name (e.g. "git.exe", "node.exe"). Best-effort.
    pub name: String,
    /// Current working directory if this process was identified by the CWD fallback.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Sample of paths inside the workgroup that this process holds.
    /// Capped at `MAX_FILES_PER_PROCESS`.
    pub files: Vec<String>,
}

#[cfg(windows)]
pub(crate) const MAX_FILES_PER_PROCESS: usize = 5;

#[cfg(any(windows, test))]
fn win32_meaning(code: u32) -> &'static str {
    match code {
        2 => "File not found",
        5 => "Access denied",
        32 => "Sharing violation",
        33 => "Lock violation",
        87 => "Invalid parameter",
        234 => "More data available",
        1224 => "User mapped file",
        _ => "Unknown Win32 error",
    }
}

#[cfg(any(windows, test))]
pub(crate) fn win32_error(context: &str, code: u32) -> DiagnosticError {
    let meaning = win32_meaning(code);
    DiagnosticError {
        message: format!("{context}: WIN32_ERROR={code} ({meaning})"),
        code: Some(code),
        meaning: Some(meaning.to_string()),
    }
}

#[cfg(windows)]
pub(crate) fn diagnostic_error(message: impl Into<String>) -> DiagnosticError {
    DiagnosticError {
        message: message.into(),
        code: None,
        meaning: None,
    }
}
