//! Finds credentials by their shape in the text of a process start: the
//! arguments, a command line, or what the child printed. It covers what the
//! exact environment values of [`super::registry`] cannot know: a key that was
//! written as an argument.
//!
//! Two shapes count: a value after a secret name (`--api-key VALUE`,
//! `API_KEY=VALUE`, `"apiKey": "VALUE"`), and a word with a known key prefix.
#![cfg_attr(not(test), warn(clippy::unwrap_used, clippy::expect_used))]

use std::ops::Range;

pub(super) const MASK: &str = "<redacted>";

/// Env keys whose VALUE is a secret and must never reach the log. Keyed on the name, not
/// swept over every value: a coding-agent profile legitimately carries rows like
/// `MODEL=gpt-5.6-sol`, and blanking those would shred the argv this module exists to
/// record, and the Codex error text inside `head=`.
const SECRET_KEY_MARKERS: &[&str] = &[
    "token",
    "key",
    "secret",
    "password",
    "passwd",
    "credential",
    // `AUTHORIZATION=Bearer sk-...` is a secret and neither the other markers nor the
    // URL-shape redactor catches it.
    "auth",
];

/// Beginnings of keys that are secret wherever they appear.
const KEY_PREFIXES: &[&str] = &[
    "ac-container-",
    "acst-",
    "AIza",
    "ghp_",
    "gho_",
    "ghr_",
    "ghs_",
    "ghu_",
    "github_pat_",
    "gsk_",
    "hf_",
    "sk-",
    "xai-",
];
/// Chars after a prefix that make a word a key and not a short name.
const MIN_KEY_TAIL: usize = 8;

/// True when an env row's value must be redacted out of anything we echo into the log.
/// AC's own credential env is covered by this: the only secret it carries is
/// `AGENTSCOMMANDER_TOKEN` (the other rows are paths and a binary name, which are not
/// secrets and which we deliberately print in `cwd=` / `argv=`).
pub fn is_secret_env_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    if SECRET_KEY_MARKERS.iter().any(|marker| key.contains(marker)) {
        return true;
    }
    // A personal access token (`GH_PAT`). Matched as a whole segment, never as a
    // substring: `PATH`, `PATHEXT` and `COMPATIBILITY` all contain "pat", and blanking a
    // PATH across the log would shred every path in the evidence.
    key.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|segment| segment == "pat")
}

/// A value from a secret-named row is redacted whatever its length: an explicitly named
/// `*_TOKEN` row is a secret even when it is short. The one exclusion is a purely numeric
/// value, because `MAX_TOKENS=8192` and `TOKEN_LIMIT=4096` are real config rows, and
/// blanking `8192` everywhere it appears would corrupt the evidence while protecting
/// nothing.
pub(super) fn is_redactable_value(value: &str) -> bool {
    !value.trim().is_empty() && !value.chars().all(|c| c.is_ascii_digit())
}

/// The arguments of a start, as they can be written to the log.
pub(crate) fn mask_arguments(args: &[String]) -> Vec<String> {
    mask_arguments_with(args, mask_text)
}

/// [`mask_arguments`] with the rule for the text inside one argument.
pub(super) fn mask_arguments_with(
    args: &[String],
    mask_inside: impl Fn(&str) -> String,
) -> Vec<String> {
    let mut after_secret_flag = false;
    args.iter()
        .map(|arg| {
            let is_value = after_secret_flag && !arg.starts_with('-') && is_redactable_value(arg);
            after_secret_flag = is_secret_flag(arg);
            if is_value {
                MASK.to_string()
            } else {
                mask_inside(arg)
            }
        })
        .collect()
}

/// A command line in one text, as it can be written to the log.
pub(crate) fn mask_text(text: &str) -> String {
    let mut ranges = secret_ranges(text);
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for range in ranges {
        if range.end <= last {
            continue;
        }
        if range.start >= last {
            out.push_str(&text[last..range.start]);
            out.push_str(MASK);
        }
        last = range.end;
    }
    out.push_str(&text[last..]);
    out
}

/// [`mask_text`] for each command that `text` has as `command="..."`, the form of
/// `command={:?}`. The rest of `text` does not change. Runs inside the logger: no
/// `log::*` macro and no panic.
pub(crate) fn mask_commands(text: &str) -> String {
    const FIELD: &str = "command=";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(found) = rest.find(FIELD) {
        let (before, command) = rest.split_at(found + FIELD.len());
        let end = end_of_quoted(command);
        out.push_str(before);
        out.push_str(&mask_text(&command[..end]));
        rest = &command[end..];
    }
    out.push_str(rest);
    out
}

/// Where the quoted text at the start of `text` ends, before its closing quote.
/// Zero when there is none there. All of `text` when it does not close, or when its
/// quote is already escaped because an error was written with `{:?}` again.
fn end_of_quoted(text: &str) -> usize {
    let bytes = text.as_bytes();
    match bytes.first() {
        Some(b'"') => {
            let mut escaped = false;
            bytes[1..]
                .iter()
                .position(|&byte| {
                    let closes = byte == b'"' && !escaped;
                    escaped = byte == b'\\' && !escaped;
                    closes
                })
                .map_or(bytes.len(), |length| length + 1)
        }
        Some(b'\\') if after_quote(bytes, 0) > 0 => bytes.len(),
        _ => 0,
    }
}

fn is_secret_flag(arg: &str) -> bool {
    arg.starts_with('-') && arg.bytes().all(is_name_byte) && is_secret_env_key(arg)
}

/// Byte ranges of the secret values of `text`, on char boundaries. They can
/// overlap.
pub(super) fn secret_ranges(text: &str) -> Vec<Range<usize>> {
    let bytes = text.as_bytes();
    let mut ranges = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let end = scan(bytes, at, is_name_byte);
        if end == at {
            at += 1;
            continue;
        }
        let word = &text[at..end];
        if is_known_key(word) {
            ranges.push(at..scan(bytes, end, is_key_byte));
        } else if is_secret_env_key(word) {
            if let Some(mut value) = value_after(text, end, word.starts_with('-')) {
                // `?key=VALUE&alt=json`: the rest of a URL query is not the value.
                if at > 0 && matches!(bytes[at - 1], b'?' | b'&') {
                    value.end = scan(bytes, value.start, |byte| byte != b'&').min(value.end);
                }
                ranges.push(value);
            }
        }
        at = end;
    }
    ranges
}

fn is_known_key(word: &str) -> bool {
    KEY_PREFIXES.iter().any(|prefix| {
        word.strip_prefix(prefix)
            .is_some_and(|tail| tail.len() >= MIN_KEY_TAIL)
    })
}

/// The value that belongs to a secret name ending at `name_end`: after `=` or
/// `:`, or, for a flag, after spaces.
fn value_after(text: &str, name_end: usize, is_flag: bool) -> Option<Range<usize>> {
    let bytes = text.as_bytes();
    let quoted = after_quote(bytes, name_end);
    let separator = scan(bytes, quoted, is_space);
    let value_start = if matches!(bytes.get(separator), Some(b'=' | b':')) {
        scan(bytes, separator + 1, is_space)
    } else if is_flag && separator > quoted && bytes.get(separator) != Some(&b'-') {
        separator
    } else {
        return None;
    };
    let value = value_at(bytes, value_start);
    // `Authorization: Bearer VALUE`: the scheme is not the whole secret.
    let scheme = &text[value.clone()];
    if scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("basic") {
        let credential = value_at(bytes, scan(bytes, value.end, is_space));
        return Some(value.start..credential.end.max(value.end));
    }
    // `{"max_tokens":8192,"model":...}`: a number is a setting, not a secret. Only after
    // a quoted name does a `,` end the value: in `--password 1234,abc` it is part of it.
    let first = if quoted > name_end {
        text[value.clone()].split([',', '}', ']']).next()?
    } else {
        &text[value.clone()]
    };
    is_redactable_value(first).then_some(value)
}

/// One value: up to its closing quote, or up to a space when it has none.
fn value_at(bytes: &[u8], at: usize) -> Range<usize> {
    let start = after_quote(bytes, at);
    let end = if start > at {
        let quote = bytes[start - 1];
        scan(bytes, start, |byte| byte != quote)
    } else {
        scan(bytes, start, |byte| !is_space(byte))
    };
    start..end
}

/// Past one quote, plain or escaped any number of times, when there is one at `at`.
fn after_quote(bytes: &[u8], at: usize) -> usize {
    let quote = scan(bytes, at, |byte| byte == b'\\');
    match bytes.get(quote) {
        Some(b'"' | b'\'') => quote + 1,
        _ => at,
    }
}

fn scan(bytes: &[u8], start: usize, accepts: impl Fn(u8) -> bool) -> usize {
    bytes[start..]
        .iter()
        .position(|&byte| !accepts(byte))
        .map_or(bytes.len(), |length| start + length)
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn is_key_byte(byte: u8) -> bool {
    is_name_byte(byte) || byte == b'.'
}

fn is_space(byte: u8) -> bool {
    byte.is_ascii_whitespace()
}

#[cfg(test)]
mod tests;
