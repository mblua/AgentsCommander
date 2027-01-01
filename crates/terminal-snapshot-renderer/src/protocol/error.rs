//! `ProtocolError`: why snapshot protocol data was refused.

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
