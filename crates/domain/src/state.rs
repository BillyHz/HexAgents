use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{DomainError, Result};

/// Normalized execution state of an observed coding agent session.
///
/// State transition graph (PRD):
/// `discovered -> starting -> working -> (blocked <-> working | idle | completed | failed | cancelled)`
/// with safe forward-compatible handling for `Unknown`.
///
/// Human Authority invariant: NO observed `AgentState` ever authorizes automatic
/// permission approvals (`authorizes_auto_approval()` always returns `false`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AgentState {
    Discovered,
    Starting,
    Working,
    Blocked,
    Idle,
    Completed,
    Failed,
    Cancelled,
    Unknown(String),
}

impl AgentState {
    /// Returns the canonical string identifier for this state.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Discovered => "discovered",
            Self::Starting => "starting",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Idle => "idle",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Unknown(raw) if !raw.is_empty() => raw.as_str(),
            Self::Unknown(_) => "unknown",
        }
    }

    /// Parses a raw status string (including Herdr wire values such as `"done"`)
    /// into a normalized [`AgentState`], preserving unrecognized values in [`AgentState::Unknown`].
    pub fn parse_normalized(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "discovered" => Self::Discovered,
            "starting" => Self::Starting,
            "working" => Self::Working,
            "blocked" => Self::Blocked,
            "idle" => Self::Idle,
            "completed" | "done" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" | "canceled" => Self::Cancelled,
            _ => Self::Unknown(raw.trim().to_string()),
        }
    }

    /// Returns `true` if this state is terminal and no further transitions are valid.
    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }

    /// Human Authority invariant: observed agent states NEVER authorize automatic
    /// permission approvals. Privileged actions always require an explicit,
    /// short-lived, single-action [`crate::ApprovalToken`].
    #[inline]
    pub const fn authorizes_auto_approval(&self) -> bool {
        false
    }

    /// Validates whether transitioning from `self` to `next` is permitted by the
    /// deterministic HexAgents agent lifecycle state machine.
    pub fn can_transition_to(&self, next: &Self) -> bool {
        if self.is_terminal() {
            return false;
        }

        match (self, next) {
            // Discovered must start before working, or terminate early / degrade to unknown.
            (
                Self::Discovered,
                Self::Starting | Self::Failed | Self::Cancelled | Self::Unknown(_),
            ) => true,
            // Starting can enter working, blocked, idle, terminal failure/cancel, or unknown.
            (
                Self::Starting,
                Self::Working
                | Self::Blocked
                | Self::Idle
                | Self::Failed
                | Self::Cancelled
                | Self::Unknown(_),
            ) => true,
            // Working can transition to blocked, idle, any terminal state, or unknown.
            (
                Self::Working,
                Self::Blocked
                | Self::Idle
                | Self::Completed
                | Self::Failed
                | Self::Cancelled
                | Self::Unknown(_),
            ) => true,
            // Blocked can resume working, settle to idle, terminate, or degrade to unknown.
            (
                Self::Blocked,
                Self::Working
                | Self::Idle
                | Self::Completed
                | Self::Failed
                | Self::Cancelled
                | Self::Unknown(_),
            ) => true,
            // Idle can resume working, become blocked, complete, fail, cancel, or become unknown.
            (
                Self::Idle,
                Self::Working
                | Self::Blocked
                | Self::Completed
                | Self::Failed
                | Self::Cancelled
                | Self::Unknown(_),
            ) => true,
            // Unknown can safely recover into any active or terminal state (except backwards to discovered).
            (
                Self::Unknown(_),
                Self::Starting
                | Self::Working
                | Self::Blocked
                | Self::Idle
                | Self::Completed
                | Self::Failed
                | Self::Cancelled
                | Self::Unknown(_),
            ) => true,
            // Idempotent self-transitions for non-terminal states.
            (a, b) if a == b => true,
            _ => false,
        }
    }

    /// Attempts to transition from `self` to `next`, returning an error if disallowed.
    pub fn transition_to(&self, next: Self) -> Result<Self> {
        if self.can_transition_to(&next) {
            Ok(next)
        } else {
            Err(DomainError::InvalidStateTransition {
                from: self.as_str().to_string(),
                to: next.as_str().to_string(),
            })
        }
    }
}

impl fmt::Display for AgentState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for AgentState {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AgentState {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(Self::parse_normalized(&raw))
    }
}

/// High-level lifecycle status of a persisted [`crate::Run`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl RunStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Cancelled)
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RunStatus {
    type Err = DomainError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pending" => Ok(Self::Pending),
            "running" => Ok(Self::Running),
            "completed" => Ok(Self::Completed),
            "failed" => Ok(Self::Failed),
            "cancelled" | "canceled" => Ok(Self::Cancelled),
            other => Err(DomainError::ValidationError(format!(
                "unknown run status '{other}'"
            ))),
        }
    }
}

/// Lifecycle status of a bounded [`crate::Task`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Pending,
    Ready,
    InProgress,
    Completed,
    Failed,
    Cancelled,
}

impl TaskStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Ready => "ready",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

impl fmt::Display for TaskStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_happy_path_transitions() {
        let state = AgentState::Discovered
            .transition_to(AgentState::Starting)
            .unwrap()
            .transition_to(AgentState::Working)
            .unwrap()
            .transition_to(AgentState::Blocked)
            .unwrap()
            .transition_to(AgentState::Working)
            .unwrap()
            .transition_to(AgentState::Idle)
            .unwrap()
            .transition_to(AgentState::Completed)
            .unwrap();
        assert_eq!(state, AgentState::Completed);
        assert!(state.is_terminal());
    }

    #[test]
    fn terminal_states_reject_further_transitions() {
        for terminal in [
            AgentState::Completed,
            AgentState::Failed,
            AgentState::Cancelled,
        ] {
            assert!(!terminal.can_transition_to(&AgentState::Working));
            assert!(!terminal.can_transition_to(&AgentState::Starting));
            assert!(!terminal.can_transition_to(&AgentState::Idle));
            assert!(terminal.transition_to(AgentState::Working).is_err());
        }
    }

    #[test]
    fn discovered_cannot_jump_directly_to_working_or_completed() {
        assert!(!AgentState::Discovered.can_transition_to(&AgentState::Working));
        assert!(!AgentState::Discovered.can_transition_to(&AgentState::Completed));
        assert!(AgentState::Discovered.can_transition_to(&AgentState::Starting));
    }

    #[test]
    fn no_agent_state_ever_authorizes_auto_approval() {
        let all_states = [
            AgentState::Discovered,
            AgentState::Starting,
            AgentState::Working,
            AgentState::Blocked,
            AgentState::Idle,
            AgentState::Completed,
            AgentState::Failed,
            AgentState::Cancelled,
            AgentState::Unknown("custom_state".to_string()),
        ];

        for state in all_states {
            assert!(
                !state.authorizes_auto_approval(),
                "state {state} must never authorize auto-approval"
            );
        }
    }

    #[test]
    fn parses_herdr_done_and_unknown_states() {
        assert_eq!(AgentState::parse_normalized("done"), AgentState::Completed);
        assert_eq!(
            AgentState::parse_normalized("awaiting_tool_v2"),
            AgentState::Unknown("awaiting_tool_v2".to_string())
        );
    }
}
