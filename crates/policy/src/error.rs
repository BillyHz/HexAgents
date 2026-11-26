use thiserror::Error;

/// Errors returned by [`crate::PolicyEngine`], [`crate::ApprovalBroker`], and audit export.
#[derive(Debug, Error)]
pub enum PolicyError {
    #[error("path '{candidate}' escapes workspace root '{workspace_root}': {reason}")]
    PathEscape {
        workspace_root: String,
        candidate: String,
        reason: String,
    },

    #[error("command injection metacharacter detected: '{token}'")]
    CommandInjection { token: String },

    #[error("command '{command}' is denied by policy: {reason}")]
    CommandDenied { command: String, reason: String },

    #[error("adapter '{adapter_key}' is not authorized for permission '{permission}'")]
    PermissionDenied {
        adapter_key: String,
        permission: String,
    },

    #[error("observed agent state '{state}' can never authorize automatic approval")]
    StateCannotApprove { state: String },

    #[error("approval token '{token_id}' is forged or unrecognized")]
    ForgedToken { token_id: String },

    #[error("approval token '{token_id}' has already been consumed (replay rejected)")]
    ReplayedToken { token_id: String },

    #[error("approval token '{token_id}' expired at {expired_at}")]
    ExpiredToken {
        token_id: String,
        expired_at: String,
    },

    #[error("approval token run mismatch: expected '{expected}', got '{actual}'")]
    RunMismatch { expected: String, actual: String },

    #[error("approval token action mismatch: expected '{expected}', got '{actual}'")]
    ActionMismatch { expected: String, actual: String },

    #[error("approval request '{request_id}' not found")]
    RequestNotFound { request_id: String },

    #[error(transparent)]
    Domain(#[from] hexagents_domain::DomainError),

    #[error(transparent)]
    Storage(#[from] hexagents_storage::StorageError),

    #[error("json serialization error: {0}")]
    Json(#[from] serde_json::Error),
}
