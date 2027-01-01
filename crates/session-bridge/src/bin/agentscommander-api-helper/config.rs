//! Environment and argument helpers for the API helper: API URL, bearer token
//! and UTF-8 argument parsing. Owns no state; it only reads the process env
//! and argv.

use crate::report::report_code;
use std::env;
use std::ffi::OsString;

pub(crate) type HelperResult<T> = Result<T, String>;

pub(crate) fn api_url() -> HelperResult<String> {
    env::var("AGENTSCOMMANDER_API_URL")
        .map(|value| value.trim_end_matches('/').to_string())
        .map_err(report_code("api_url_unavailable"))
}

fn api_token() -> HelperResult<String> {
    env::var("AGENTSCOMMANDER_API_TOKEN").map_err(report_code("api_token_unavailable"))
}

pub(crate) fn authorization_value() -> HelperResult<String> {
    Ok(format!("Bearer {}", api_token()?))
}

pub(crate) fn next_utf8(
    iter: &mut impl Iterator<Item = OsString>,
    code: &'static str,
) -> HelperResult<String> {
    iter.next()
        .ok_or_else(|| code.to_string())?
        .into_string()
        .map_err(report_code(code))
}
