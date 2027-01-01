//! Compiling the user's per-agent context regex.
//!
//! The engine ships no anchoring rules of its own: `%`-required, column-2-anchored and
//! glyph-required all live in the pattern, because the pattern is per-agent user
//! configuration. What lives here is the little that must be true of ANY pattern.

use regex::{Regex, RegexBuilder};

/// Pre-#5932 suggestion still stored in settings.
pub const LEGACY_CLAUDE_CONTEXT_REGEX: &str = r"(?:\[[^\]]+\] ctx|^ {2}Context [░█]+) (\d{1,3})%";
/// Must match `CLAUDE_CONTEXT_REGEX` in src/shared/profile-utils.ts byte-for-byte.
pub const CLAUDE_CONTEXT_REGEX: &str =
    r"(?:^ {2}Context [░█]+|^.*?\[[^\]]+\] ctx|\| ctx) (\d{1,3})%|\| ctx --";

pub fn effective_source(source: &str, is_claude: bool) -> &str {
    if is_claude && source == LEGACY_CLAUDE_CONTEXT_REGEX {
        CLAUDE_CONTEXT_REGEX
    } else {
        source
    }
}

/// A compiled context regex, kept with the source string it came from so the scraper can
/// tell a changed pattern from an unchanged one without recompiling to find out.
#[derive(Debug)]
pub struct ContextPattern {
    regex: Regex,
    source: String,
}

impl ContextPattern {
    pub fn regex(&self) -> &Regex {
        &self.regex
    }

    pub fn source(&self) -> &str {
        &self.source
    }
}

/// `regex` 1.x has no backtracking and is linear-time by construction, so a hostile
/// pattern cannot burn CPU here. It can still ask for an enormous compiled program, so the
/// size limit is the bound that matters: past it, compilation FAILS rather than allocating.
const SIZE_LIMIT_BYTES: usize = 1024 * 1024;

/// Compile a user-supplied pattern, or say why it cannot be one.
///
/// The error is for `app.log` and for the UI if it ever wants to surface it in Settings; the
/// engine itself treats every failure the same way - the reading is unavailable.
pub fn compile(source: &str) -> Result<ContextPattern, String> {
    let regex = RegexBuilder::new(source)
        .size_limit(SIZE_LIMIT_BYTES)
        .build()
        .map_err(|e| e.to_string())?;

    // Capture group 1 IS the reading. A pattern without one can never produce a number, so
    // it is rejected here rather than matching happily forever and reporting nothing.
    if regex.captures_len() < 2 {
        return Err(format!(
            "context regex has no capture group 1 (the percentage): {source}"
        ));
    }

    Ok(ContextPattern {
        regex,
        source: source.to_string(),
    })
}

#[cfg(test)]
mod tests;
