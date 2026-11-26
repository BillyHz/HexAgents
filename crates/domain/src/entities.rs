use std::fmt;
use std::str::FromStr;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::capabilities::AgentCapabilities;
use crate::error::DomainError;
use crate::state::{AgentState, RunStatus, TaskStatus};

/// Repository workspace tracked by HexAgents and optionally associated with a Herdr workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub branch: Option<String>,
    pub herdr_workspace_id: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Workspace {
    pub fn new(
        name: impl Into<String>,
        root_path: impl Into<String>,
        branch: Option<String>,
        herdr_workspace_id: Option<String>,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: format!("ws-{}", Uuid::new_v4()),
            name: name.into(),
            root_path: root_path.into(),
            branch,
            herdr_workspace_id,
            created_at: now,
            updated_at: now,
        }
    }
}

/// User-owned outcome and constraints for coordinated multi-agent execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Objective {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub description: String,
    pub constraints: Vec<String>,
    pub created_at: DateTime<Utc>,
}

/// Bounded unit of work with dependencies and acceptance criteria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub objective_id: Option<String>,
    pub workspace_id: String,
    pub title: String,
    pub prompt: String,
    pub acceptance_criteria: Vec<String>,
    pub dependencies: Vec<String>,
    pub status: TaskStatus,
    pub created_at: DateTime<Utc>,
}

/// One execution attempt of an agent against a workspace (and optional task).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub task_id: Option<String>,
    pub workspace_id: String,
    pub agent_key: String,
    pub status: RunStatus,
    pub prompt: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub error_message: Option<String>,
}

impl Run {
    pub fn new(
        workspace_id: impl Into<String>,
        task_id: Option<String>,
        agent_key: impl Into<String>,
        prompt: impl Into<String>,
    ) -> Self {
        Self {
            id: format!("run-{}", Uuid::new_v4()),
            task_id,
            workspace_id: workspace_id.into(),
            agent_key: agent_key.into(),
            status: RunStatus::Running,
            prompt: prompt.into(),
            started_at: Utc::now(),
            finished_at: None,
            error_message: None,
        }
    }
}

/// Runtime agent session bound to a Herdr pane and tracked within a [`Run`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: String,
    pub run_id: String,
    pub agent_key: String,
    pub pane_id: String,
    pub session_ref: Option<String>,
    pub state: AgentState,
    pub capabilities: AgentCapabilities,
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl AgentSession {
    pub fn new(
        run_id: impl Into<String>,
        agent_key: impl Into<String>,
        pane_id: impl Into<String>,
        capabilities: AgentCapabilities,
    ) -> Self {
        let now = Utc::now();
        Self {
            id: format!("sess-{}", Uuid::new_v4()),
            run_id: run_id.into(),
            agent_key: agent_key.into(),
            pane_id: pane_id.into(),
            session_ref: None,
            state: AgentState::Starting,
            capabilities,
            started_at: now,
            updated_at: now,
        }
    }
}

/// Exclusive ownership lease of a Git worktree by one writing run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeLease {
    pub id: String,
    pub workspace_id: String,
    pub run_id: String,
    pub path: String,
    pub branch: String,
    pub acquired_at: DateTime<Utc>,
    pub released_at: Option<DateTime<Utc>>,
}

/// Classification of a persisted run [`Artifact`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactKind {
    Diff,
    Patch,
    Log,
    Plan,
    TestOutput,
    Screenshot,
    Report,
}

impl ArtifactKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Diff => "diff",
            Self::Patch => "patch",
            Self::Log => "log",
            Self::Plan => "plan",
            Self::TestOutput => "test_output",
            Self::Screenshot => "screenshot",
            Self::Report => "report",
        }
    }
}

impl fmt::Display for ArtifactKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ArtifactKind {
    type Err = DomainError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "diff" => Ok(Self::Diff),
            "patch" => Ok(Self::Patch),
            "log" => Ok(Self::Log),
            "plan" => Ok(Self::Plan),
            "test_output" => Ok(Self::TestOutput),
            "screenshot" => Ok(Self::Screenshot),
            "report" => Ok(Self::Report),
            other => Err(DomainError::ValidationError(format!(
                "unknown artifact kind '{other}'"
            ))),
        }
    }
}

/// Persisted output artifact produced during a [`Run`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artifact {
    pub id: String,
    pub run_id: String,
    pub kind: ArtifactKind,
    pub content: String,
    pub created_at: DateTime<Utc>,
}

impl Artifact {
    pub fn new(run_id: impl Into<String>, kind: ArtifactKind, content: impl Into<String>) -> Self {
        Self {
            id: format!("art-{}", Uuid::new_v4()),
            run_id: run_id.into(),
            kind,
            content: content.into(),
            created_at: Utc::now(),
        }
    }
}

/// Immutable audit record of a domain transition or runtime observation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub seq: i64,
    pub workspace_id: Option<String>,
    pub run_id: Option<String>,
    pub session_id: Option<String>,
    pub kind: String,
    pub payload_json: String,
    pub timestamp: DateTime<Utc>,
}

impl Event {
    pub fn new(
        workspace_id: Option<String>,
        run_id: Option<String>,
        session_id: Option<String>,
        kind: impl Into<String>,
        payload: &serde_json::Value,
    ) -> Self {
        Self {
            id: format!("evt-{}", Uuid::new_v4()),
            seq: 0,
            workspace_id,
            run_id,
            session_id,
            kind: kind.into(),
            payload_json: serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string()),
            timestamp: Utc::now(),
        }
    }
}
