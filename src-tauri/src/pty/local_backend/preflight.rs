//! Preflight launch description: what the CLI spawn would run, as plain data.
//! `LocalProcessBackend::prepare_preflight_launch` prepares the launch and its command.

use super::launch::PreparedLaunch;
use crate::pty::backend::PreflightLaunch;

/// Turns one prepared launch and its command into the exact program, args, Windows command
/// line, cwd and full env the CLI would get from `prepare_launch` + `prepare_spawn_command`.
pub(super) fn describe_launch(
    launch: PreparedLaunch,
    cwd: String,
    command: &portable_pty::CommandBuilder,
) -> PreflightLaunch {
    let windows_raw_args = cfg!(windows).then(|| {
        launch
            .args
            .iter()
            .map(|a| pty_quoted(a))
            .collect::<Vec<_>>()
            .join(" ")
    });
    PreflightLaunch {
        program: launch.program,
        args: launch.args,
        windows_raw_args,
        cwd,
        env: command
            .iter_full_env_as_str()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
    }
}

/// Copy of portable-pty 0.9.0 `cmdbuilder.rs::append_quoted`, so a preflight gets the
/// same Windows command line as the PTY child. A non-empty argument with no space, tab,
/// `\n`, `\v` or `"` is copied verbatim; otherwise it is wrapped in `"`, a backslash run
/// before `"` is doubled plus one (escaping the `"`), a run at the end is doubled, and
/// other runs are copied.
pub(super) fn pty_quoted(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '\n', '\u{0b}', '"']) {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut chars = arg.chars().peekable();
    loop {
        let mut backslashes = 0;
        while chars.peek() == Some(&'\\') {
            chars.next();
            backslashes += 1;
        }
        match chars.next() {
            None => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2));
                break;
            }
            Some('"') => {
                out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                out.push('"');
            }
            Some(c) => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
            }
        }
    }
    out.push('"');
    out
}
