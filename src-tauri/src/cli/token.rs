//! Shape check of the `--token` argument, shared by the verbs that take one. It reads the
//! persisted root and master tokens and never creates, repairs or saves them.

/// CLI-side SHAPE validation for a session token. Returns `Ok((token_string, is_root))`
/// on success, or an error message on failure. `is_root` is true when the token matches
/// the persisted `settings.root_token` or `master-token.txt`.
///
/// This is NOT an authorization check. It only ensures the token exists and is parseable
/// as a UUID (or matches the binary's root/master token). The real per-session token check
/// happens at the daemon mailbox boundary (`phone::mailbox::process_message`), which
/// calls `SessionManager::find_by_token` against the live in-memory session set.
///
/// Consequence: any valid UUID-shaped string passes this check. A UUID issued by a
/// different binary instance will pass here but be rejected by the daemon's mailbox.
/// Documented in `cli::Cli`'s `after_help` under TOKEN VALIDATION MODEL.
pub fn validate_cli_token(token: &Option<String>) -> Result<(String, bool), String> {
    let token = match token {
        Some(t) if !t.is_empty() => t.clone(),
        _ => {
            return Err(
                "Error: --token is required. In agent sessions, pass AGENTSCOMMANDER_TOKEN \
                 from the environment. If it is unavailable, restart or respawn the session."
                    .to_string(),
            );
        }
    };

    // Compare the persisted root token without generating, repairing or saving it.
    let settings = crate::config::settings::load_settings_for_cli();
    if settings.root_token.as_deref() == Some(&token) {
        return Ok((token, true));
    }

    // Accept master token from persisted file
    if crate::filesystem::master_token::matches(crate::config::config_dir().as_deref(), &token) {
        return Ok((token, true));
    }

    // Otherwise must be a valid UUID (all session tokens are UUIDs)
    if uuid::Uuid::parse_str(&token).is_err() {
        return Err(
            "Error: invalid token supplied. Expected a valid session token (UUID) or root token. \
             In agent sessions, use AGENTSCOMMANDER_TOKEN from the environment. If validation \
             keeps failing, restart or respawn the session."
                .to_string(),
        );
    }

    Ok((token, false))
}
