//! Compiling the patterns that approve a coding agent's helper child processes.
//!
//! A pattern must match the WHOLE file name of the executable, so `memory` does not approve
//! `codebase-memory-mcp`. A match never skips the structural checks of
//! `filesystem::processes::scan_tree`.

use regex::{Regex, RegexBuilder};

/// Must match `MAX_HELPER_PATTERN_BYTES` in `src/shared/response-close-helpers.ts`.
const MAX_HELPER_PATTERN_BYTES: usize = 256;
/// `regex` is linear-time, but a pattern can still ask for a huge program.
const SIZE_LIMIT_BYTES: usize = 256 * 1024;

/// Programs that run real work, plus one name no program has. Matching any of them makes a
/// pattern broad.
const BROAD_PROBES: &str = "sh bash dash zsh fish node bun deno python3 python3.13 ruby java \
                            cargo rustc git make sleep unlikely_Program-0";

pub(crate) fn compile(source: &str) -> Result<Regex, String> {
    if source.trim().is_empty() {
        return Err("The pattern is empty.".to_string());
    }
    if source.len() > MAX_HELPER_PATTERN_BYTES {
        return Err(format!(
            "The pattern is longer than {MAX_HELPER_PATTERN_BYTES} bytes."
        ));
    }
    // Alone first: `a)|(b` is invalid, but would compile inside the group below.
    build(source)?;
    build(&format!(r"\A(?:{source})\z"))
}

fn build(source: &str) -> Result<Regex, String> {
    RegexBuilder::new(source)
        .size_limit(SIZE_LIMIT_BYTES)
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) fn is_broad(pattern: &Regex) -> bool {
    BROAD_PROBES.split(' ').any(|name| pattern.is_match(name))
}

#[cfg(test)]
mod tests;
