//! Screenshot hotkey syntax shared by settings validation and platform registration.

/// Modifier supported by screenshot hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyModifier {
    Ctrl,
}

/// A validated hotkey ready for platform-specific registration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedHotkey {
    pub modifier: HotkeyModifier,
    /// Normalized uppercase key, e.g. `'Q'` or `'1'`.
    pub key: char,
}

/// Parse `"Ctrl+Q"`, `"control+q"`, `"CTRL+Q"`, etc. into a [`ParsedHotkey`].
///
/// Accepts Ctrl or Control and one ASCII letter or digit, ignoring case and
/// surrounding whitespace. Validation never registers a global shortcut.
pub fn parse_screenshot_hotkey(value: &str) -> Result<ParsedHotkey, String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err("hotkey must not be empty".to_string());
    }
    let parts: Vec<&str> = trimmed.split('+').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(format!(
            "hotkey '{value}' must be one modifier plus one key, e.g. Ctrl+Q"
        ));
    }
    let modifier = match parts[0].to_ascii_lowercase().as_str() {
        "ctrl" | "control" => HotkeyModifier::Ctrl,
        other => {
            return Err(format!(
                "unsupported modifier '{other}'; only Ctrl is supported"
            ))
        }
    };
    let key_str = parts[1];
    let mut chars = key_str.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase(),
        _ => {
            return Err(format!(
                "hotkey key '{key_str}' must be a single letter or digit"
            ))
        }
    };
    Ok(ParsedHotkey { modifier, key })
}
