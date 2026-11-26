//! Pure core domain model for HexAgents.
//!
//! Architectural boundary: this crate intentionally has ZERO dependencies on Tauri,
//! React, SQLite, Tokio, or `herdr-client` so domain invariants can be tested and
//! shared cleanly across the daemon, CLI, storage layer, and desktop backend.

pub mod approval;
pub mod capabilities;
pub mod entities;
pub mod error;
pub mod redaction;
pub mod state;

pub use approval::{ApprovalRequest, ApprovalStatus, ApprovalToken};
pub use capabilities::{
    AdapterProfile, AgentCapabilities, builtin_adapter_profiles, resolve_adapter_profile,
};
pub use entities::{
    AgentSession, Artifact, ArtifactKind, Event, Objective, Run, Task, Workspace, WorktreeLease,
};
pub use error::{DomainError, Result};
pub use redaction::{REDACTED_PLACEHOLDER, redact_json_string, redact_json_value, redact_secrets};
pub use state::{AgentState, RunStatus, TaskStatus};
