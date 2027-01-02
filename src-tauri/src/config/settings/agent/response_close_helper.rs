//! Approved response-close helpers of one coding agent, as the user wrote them.
//! Owns the stored rule shape and its tolerant decode. It does not compile patterns: that is
//! `pty::response_close::helper_pattern`.

use crate::config::settings::field::default_true;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// A longer list approves nothing. Must match `MAX_RESPONSE_CLOSE_HELPERS` in
/// `src/shared/response-close-helpers.ts`.
const MAX_RESPONSE_CLOSE_HELPERS: usize = 16;

/// Unknown keys make the entry `Invalid`, so a rule from a newer version never approves more
/// than its author meant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResponseCloseHelper {
    pub pattern: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// `Invalid` keeps any other JSON value verbatim, so one bad entry never fails settings.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum ResponseCloseHelperEntry {
    Valid(ResponseCloseHelper),
    Invalid(Value),
}

impl<'de> Deserialize<'de> for ResponseCloseHelperEntry {
    /// Only an object can be a rule: a derived struct also decodes from an array, by position.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.is_object() {
            if let Ok(helper) = ResponseCloseHelper::deserialize(&value) {
                return Ok(Self::Valid(helper));
            }
        }
        Ok(Self::Invalid(value))
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ResponseCloseHelpers(Vec<ResponseCloseHelperEntry>);

impl<'de> Deserialize<'de> for ResponseCloseHelpers {
    /// A value that is not an array reads as no helpers.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Self(serde_json::from_value(value).unwrap_or_default()))
    }
}

impl ResponseCloseHelpers {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn enabled_patterns(&self) -> Vec<String> {
        if self.0.len() > MAX_RESPONSE_CLOSE_HELPERS {
            return Vec::new();
        }
        self.0
            .iter()
            .filter_map(|entry| match entry {
                ResponseCloseHelperEntry::Valid(helper) if helper.enabled => {
                    Some(helper.pattern.clone())
                }
                _ => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
