use thiserror::Error;

/// Errors produced by an [`crate::AgentAdapter`] implementation.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AdapterError {
    #[error("adapter does not support operation '{0}'")]
    Unsupported(&'static str),

    #[error("invalid adapter input: {0}")]
    InvalidInput(String),

    #[error("unsafe command argument rejected: {0}")]
    UnsafeArgument(String),

    #[error("agent binary '{binary}' is not installed")]
    NotInstalled { binary: String },

    #[error("agent authentication required: {0}")]
    AuthRequired(String),

    #[error("adapter probe failed: {0}")]
    ProbeFailed(String),
}
