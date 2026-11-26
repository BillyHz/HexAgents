use hexagents_workspace::WorkspaceError;
use thiserror::Error;

/// Errors returned by task graph validation and bounded parallel scheduling.
#[derive(Debug, Error)]
pub enum OrchestrationError {
    #[error("invalid task definition: {0}")]
    InvalidTask(String),

    #[error("duplicate task ID in graph: '{0}'")]
    DuplicateTaskId(String),

    #[error("task '{0}' cannot depend on itself")]
    SelfDependency(String),

    #[error("task '{task_id}' depends on unknown task '{dependency_id}'")]
    UnknownDependency {
        task_id: String,
        dependency_id: String,
    },

    #[error("dependency cycle detected involving tasks: {}", .0.join(", "))]
    CycleDetected(Vec<String>),

    #[error("invalid max_parallelism ({0}): must be at least 1")]
    InvalidParallelism(usize),

    #[error("workspace error: {0}")]
    Workspace(#[from] WorkspaceError),

    #[error("task '{task_id}' execution failed: {message}")]
    ExecutionFailed { task_id: String, message: String },
}

pub type Result<T> = std::result::Result<T, OrchestrationError>;
