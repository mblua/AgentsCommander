use super::*;

fn compiled(source: &str) -> Regex {
    compile(source).unwrap_or_else(|error| panic!("{source:?} must compile: {error}"))
}

#[test]
fn a_pattern_matches_only_the_whole_file_name() {
    for source in [
        "codebase-memory-mcp",
        "^codebase-memory-mcp$",
        "codebase-memory(-mcp)?",
        "codebase|codebase-memory-mcp",
    ] {
        let pattern = compiled(source);
        assert!(pattern.is_match("codebase-memory-mcp"), "{source}");
        assert!(!pattern.is_match("codebase-memory-mcp2"), "{source}");
        assert!(!pattern.is_match("my-codebase-memory-mcp"), "{source}");
    }
    assert!(!compiled("memory").is_match("codebase-memory-mcp"));
    assert!(!compiled("(?m)^x$").is_match("y\nx"));
}

#[test]
fn invalid_and_oversized_patterns_are_refused() {
    for source in ["", "  ", "(", "a)|(b", r"\w{50}"] {
        assert!(compile(source).is_err(), "{source:?} must be refused");
    }
    assert!(compile(&"a".repeat(MAX_HELPER_PATTERN_BYTES)).is_ok());
    assert!(compile(&"a".repeat(MAX_HELPER_PATTERN_BYTES + 1)).is_err());
    assert!(compile(r"[\w.-]+-mcp").is_ok());
}

#[test]
fn only_patterns_that_reach_ordinary_programs_are_broad() {
    for source in [
        ".*", ".+", "node", "python.*", "[a-z]+", ".{8,}", "(?i)BASH",
    ] {
        assert!(is_broad(&compiled(source)), "{source} must be broad");
    }
    for source in ["codebase-memory-mcp", ".*-mcp", "codex-code-mode-host"] {
        assert!(!is_broad(&compiled(source)), "{source} must not be broad");
    }
}
