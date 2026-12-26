//! Web access auth: `WebAccessToken`, the WebSocket token kept separate from `MasterToken`,
//! with a constant-time `matches` check, and `read_persisted_web_token` for loading a
//! saved token.

/// Dedicated token for WebSocket authentication.
/// Separate from `MasterToken` to limit blast radius if captured via network sniffing.
pub struct WebAccessToken(String);

impl WebAccessToken {
    pub fn new(token: String) -> Self {
        Self(token)
    }

    /// Constant-time comparison to prevent timing oracle attacks.
    pub fn matches(&self, candidate: &str) -> bool {
        crate::token_comparison::equal(&self.0, candidate)
    }

    pub fn value(&self) -> &str {
        &self.0
    }
}

pub(crate) fn read_persisted_web_token(
    config_dir: Option<&std::path::Path>,
) -> Result<String, String> {
    let config_dir = config_dir.ok_or("No config dir")?;
    crate::filesystem::documents::read_web_access_token(config_dir)
        .map_err(|e| format!("Cannot read web token: {e}"))
}

#[cfg(test)]
mod tests;
