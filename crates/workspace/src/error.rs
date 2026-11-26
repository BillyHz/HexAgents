use std::path::PathBuf;

use thiserror::Error;

/// Errors returned by Git workspace and worktree lease operations.
#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("invalid workspace input: {0}")]
    InvalidInput(String),

    #[error("worktree lease conflict: {0}")]
    LeaseConflict(String),

    #[error("worktree lease not found: {0}")]
    LeaseNotFound(String),

    #[error("path is not a Git repository: {0}")]
    NotAGitRepository(PathBuf),

    #[error("git command `{command}` failed (exit {exit_code:?}): {stderr}")]
    GitCommandFailed {
        command: String,
        stderr: String,
        exit_code: Option<i32>,
    },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, WorkspaceError>;
