use hexagents_protocol::error_codes;
use thiserror::Error;

/// Unified error type for [`crate::HexAgentsService`] and local daemon IPC.
#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("runtime unavailable: {0}")]
    RuntimeUnavailable(String),

    #[error("storage error: {0}")]
    Storage(#[from] hexagents_storage::StorageError),

    #[error("domain error: {0}")]
    Domain(#[from] hexagents_domain::DomainError),

    #[error("herdr client error: {0}")]
    Herdr(#[from] herdr_client::HerdrError),

    #[error("protocol error: {0}")]
    Protocol(#[from] hexagents_protocol::ProtocolError),

    #[error("remote daemon error ({code}): {message}")]
    Remote { code: String, message: String },

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("internal error: {0}")]
    Internal(String),
}

impl DaemonError {
    /// Maps this error to a stable machine-readable protocol error code.
    pub fn protocol_code(&self) -> &'static str {
        match self {
            Self::Validation(_) | Self::Domain(_) => error_codes::VALIDATION_ERROR,
            Self::NotFound(_) => error_codes::NOT_FOUND,
            Self::Storage(hexagents_storage::StorageError::NotFound(_)) => error_codes::NOT_FOUND,
            Self::RuntimeUnavailable(_) | Self::Herdr(_) => error_codes::RUNTIME_UNAVAILABLE,
            Self::Json(_) | Self::Protocol(_) => error_codes::INVALID_REQUEST,
            Self::Remote { .. } | Self::Storage(_) | Self::Io(_) | Self::Internal(_) => {
                error_codes::INTERNAL_ERROR
            }
        }
    }
}

pub type Result<T> = std::result::Result<T, DaemonError>;
