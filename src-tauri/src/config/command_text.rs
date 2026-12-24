//! Raw command syntax and canonical command and environment text.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedAgentCommand {
    pub shell: String,
    pub shell_args: Vec<String>,
}

pub fn normalize_legacy_agent_command(command: &str) -> Result<NormalizedAgentCommand, String> {
    let input = command.trim_matches(|c: char| c.is_ascii_whitespace());
    if input.is_empty() {
        return Err("agent command is empty".to_string());
    }

    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut token_started = false;

    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some(q), '\\') => {
                let mut slash_count = 1;
                while matches!(chars.peek(), Some('\\')) {
                    slash_count += 1;
                    chars.next();
                }
                if chars.peek().copied() == Some(q) {
                    current.extend(std::iter::repeat_n('\\', slash_count / 2));
                    if slash_count % 2 == 1 {
                        current.push(q);
                        chars.next();
                    } else {
                        quote = None;
                        chars.next();
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', slash_count));
                }
                token_started = true;
            }
            (Some(q), c) if c == q => {
                quote = None;
                token_started = true;
            }
            (Some(_), c) => {
                current.push(c);
                token_started = true;
            }
            (None, '\'' | '"') => {
                quote = Some(ch);
                token_started = true;
            }
            (None, c) if c.is_ascii_whitespace() => {
                if token_started {
                    tokens.push(std::mem::take(&mut current));
                    token_started = false;
                }
            }
            (None, c) => {
                current.push(c);
                token_started = true;
            }
        }
    }

    if let Some(q) = quote {
        return Err(format!(
            "unclosed {} quote",
            if q == '"' { "double" } else { "single" }
        ));
    }

    if token_started {
        tokens.push(current);
    }

    let Some((shell, args)) = tokens.split_first() else {
        return Err("agent command is empty".to_string());
    };
    if shell.is_empty() {
        return Err("agent executable is empty".to_string());
    }

    Ok(NormalizedAgentCommand {
        shell: shell.clone(),
        shell_args: args.to_vec(),
    })
}

/// The effective launch command: the agent base command (the binary,
/// possibly with its own fixed args) followed by the profile cell command (extra
/// params), joined as `<base> <cell>`. Each side is trimmed; a single ASCII space
/// joins them when both are non-empty; an empty side contributes nothing (no
/// stray space). Both empty yields `""`, which `normalize_legacy_agent_command`
/// then rejects as "agent command is empty", the same failure a blank command has
/// always produced. This is the single source of truth for the concatenation rule
/// (build, drift recompute, and settings validation all call it).
pub fn compose_effective_command(agent_command: &str, cell_command: &str) -> String {
    let base = agent_command.trim();
    let cell = cell_command.trim();
    match (base.is_empty(), cell.is_empty()) {
        (true, true) => String::new(),
        (false, true) => base.to_string(),
        (true, false) => cell.to_string(),
        (false, false) => format!("{base} {cell}"),
    }
}

/// The tree's only executable-stem rule, and the byte-for-byte twin of
/// `executableTokenBasename` in `src/shared/profile-utils.ts`. It deliberately does
/// not use `std::path::Path`, which ignores `\` off Windows.
pub(crate) fn command_token_basename(token: &str) -> String {
    let normalized = token.replace('\\', "/");
    let leaf = match normalized.rsplit('/').next() {
        Some(segment) if !segment.is_empty() => segment,
        _ => normalized.as_str(),
    };
    let stem = match leaf.rsplit_once('.') {
        Some((stem, ext)) if !ext.is_empty() => stem,
        _ => leaf,
    };
    stem.to_lowercase()
}

/// `Ok(exe + lowercased args)`, or `Err(collapsed raw text)` when tokenizing fails.
pub(crate) fn canonical_command_tokens(command: &str) -> Result<Vec<String>, String> {
    match normalize_legacy_agent_command(command) {
        Ok(normalized) => {
            let mut tokens = Vec::with_capacity(normalized.shell_args.len() + 1);
            tokens.push(command_token_basename(&normalized.shell));
            tokens.extend(normalized.shell_args.iter().map(|arg| arg.to_lowercase()));
            Ok(tokens)
        }
        Err(_) => Err(command
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .join(" ")),
    }
}

/// The exact bytes `profile_content_hash` digests. Canonicalizes the RAW
/// inputs itself (callers never pre-canonicalize): env keys fold to uppercase,
/// the command becomes an argv vector (`exe`, `argc`, `a` per argument) so argv
/// boundaries survive, or `rawcmd` when it cannot be tokenized.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "the tokenizer always yields at least the executable token"
)]
pub(crate) fn profile_hash_preimage(command: &str, env: &BTreeMap<String, String>) -> String {
    use std::fmt::Write as _;
    // Fold keys for dedup/compare; value stays verbatim (raw).
    let mut normalized: BTreeMap<String, &str> = BTreeMap::new();
    for (key, value) in env {
        normalized.insert(key.to_ascii_uppercase(), value.as_str());
    }
    // Versioned, NUL-tagged serialization. NUL cannot appear in commands/env we
    // accept, and the field tags stop a value from forging a record boundary.
    let mut buf = String::from("v2\u{0}");
    match canonical_command_tokens(command) {
        Ok(tokens) => {
            let (exe, args) = tokens.split_first().expect("tokenizer yields an exe");
            let _ = write!(buf, "exe\u{0}{}\u{0}argc\u{0}{}\u{0}", exe, args.len());
            for arg in args {
                let _ = write!(buf, "a\u{0}{arg}\u{0}");
            }
        }
        Err(raw) => {
            let _ = write!(buf, "rawcmd\u{0}{raw}\u{0}");
        }
    }
    let _ = write!(buf, "envc\u{0}{}\u{0}", normalized.len());
    for (key, value) in &normalized {
        let _ = write!(buf, "k\u{0}{key}\u{0}v\u{0}{value}\u{0}");
    }
    buf
}
