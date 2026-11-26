use thiserror::Error;

/// Domain-level validation, state machine, and approval errors.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid agent state transition from '{from}' to '{to}'")]
    InvalidStateTransition { from: String, to: String },

    #[error("approval token expired at {expired_at}")]
    ApprovalTokenExpired { expired_at: String },

    #[error("approval token '{token_id}' has already been consumed")]
    ApprovalTokenAlreadyUsed { token_id: String },

    #[error("approval token action mismatch: expected '{expected}', got '{actual}'")]
    ApprovalTokenActionMismatch { expected: String, actual: String },

    #[error("approval token run mismatch: expected '{expected}', got '{actual}'")]
    ApprovalTokenRunMismatch { expected: String, actual: String },

    #[error("approval request '{request_id}' is not approved (status: {status})")]
    ApprovalRequestNotApproved { request_id: String, status: String },

    #[error("approval request '{request_id}' cannot be approved from status '{status}'")]
    ApprovalRequestNotPending { request_id: String, status: String },

    #[error("validation error: {0}")]
    ValidationError(String),
}

pub type Result<T> = std::result::Result<T, DomainError>;
