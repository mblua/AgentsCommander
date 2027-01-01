//! `ProtocolError`: why snapshot protocol data was refused.

use std::error::Error;

#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("invalid terminal snapshot protocol data")]
    Invalid,
    #[error("terminal snapshot protocol limit exceeded")]
    TooLarge,
    #[error("invalid terminal snapshot PNG")]
    InvalidPng,
    #[error("terminal snapshot serialization failed")]
    Serialization,
}

/// Conversions that drop the cause of a failure on purpose. The cause has nowhere to go:
/// callers copy and compare a `ProtocolError`, so it only says which kind of failure it was.
/// A cause can also quote the snapshot (a `serde_json` error names the value it refused), and
/// terminal content must not reach a log or a client through an error.
impl ProtocolError {
    pub(crate) fn invalid(_cause: impl Error) -> Self {
        Self::Invalid
    }

    pub(crate) fn too_large(_cause: impl Error) -> Self {
        Self::TooLarge
    }

    pub(crate) fn invalid_png(_cause: impl Error) -> Self {
        Self::InvalidPng
    }

    pub(crate) fn serialization(_cause: impl Error) -> Self {
        Self::Serialization
    }
}
