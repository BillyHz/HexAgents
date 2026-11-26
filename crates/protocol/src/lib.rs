//! Versioned local IPC protocol messages and shared runtime DTOs for HexAgents.
//!
//! Architectural boundary: this crate intentionally has ZERO dependencies on Tauri,
//! React, Tokio, SQLite, or any UI framework so protocol contracts remain lightweight
//! and reusable across the daemon, CLI, desktop shell, and future clients.

use chrono::{DateTime, Utc};
use hexagents_domain::{AgentCapabilities, AgentSession, AgentState, Event, Run, Workspace};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Current local IPC protocol version spoken by the HexAgents daemon and clients.
pub const PROTOCOL_VERSION: u32 = 1;

fn default_protocol_version() -> u32 {
    PROTOCOL_VERSION
}

fn default_agent_state() -> AgentState {
    AgentState::Unknown("unknown".to_string())
}

/// Canonical RPC method names for the HexAgents local daemon protocol.
pub mod methods {
    pub const HANDSHAKE: &str = "daemon.handshake";
    pub const SNAPSHOT: &str = "runtime.snapshot";
    pub const OPEN_WORKSPACE: &str = "workspace.open";
    pub const LIST_AGENTS: &str = "agent.list";
    pub const SUBMIT_PROMPT: &str = "run.submit_prompt";
    pub const CANCEL_RUN: &str = "run.cancel";
    pub const READ_TERMINAL: &str = "terminal.read";
}

/// Standard machine-readable error codes returned in [`ResponseEnvelope::Error`].
pub mod error_codes {
    pub const INVALID_REQUEST: &str = "invalid_request";
    pub const METHOD_NOT_FOUND: &str = "method_not_found";
    pub const NOT_FOUND: &str = "not_found";
    pub const VALIDATION_ERROR: &str = "validation_error";
    pub const RUNTIME_UNAVAILABLE: &str = "runtime_unavailable";
    pub const INTERNAL_ERROR: &str = "internal_error";
}

/// Errors produced when encoding or decoding HexAgents protocol messages.
#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("json serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("unsupported protocol version {actual}; expected <= {expected}")]
    UnsupportedVersion { expected: u32, actual: u32 },
}

/// Versioned newline-delimited JSON request envelope sent from client to daemon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub id: String,
    #[serde(default = "default_protocol_version")]
    pub version: u32,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

impl RequestEnvelope {
    /// Creates a new request envelope stamped with [`PROTOCOL_VERSION`].
    pub fn new(
        id: impl Into<String>,
        method: impl Into<String>,
        params: serde_json::Value,
    ) -> Self {
        Self {
            id: id.into(),
            version: PROTOCOL_VERSION,
            method: method.into(),
            params,
        }
    }
}

/// Versioned newline-delimited JSON response envelope sent from daemon to client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ResponseEnvelope {
    Ok {
        id: String,
        #[serde(default = "default_protocol_version")]
        version: u32,
        result: serde_json::Value,
    },
    Error {
        id: String,
        #[serde(default = "default_protocol_version")]
        version: u32,
        code: String,
        message: String,
    },
}

impl ResponseEnvelope {
    /// Builds a successful response envelope stamped with [`PROTOCOL_VERSION`].
    pub fn ok(id: impl Into<String>, result: serde_json::Value) -> Self {
        Self::Ok {
            id: id.into(),
            version: PROTOCOL_VERSION,
            result,
        }
    }

    /// Builds a typed error response envelope stamped with [`PROTOCOL_VERSION`].
    pub fn error(
        id: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self::Error {
            id: id.into(),
            version: PROTOCOL_VERSION,
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Versioned asynchronous event envelope pushed by the daemon to subscribers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonEventEnvelope {
    #[serde(default = "default_protocol_version")]
    pub version: u32,
    #[serde(default)]
    pub seq: u64,
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    pub timestamp: DateTime<Utc>,
}

impl DaemonEventEnvelope {
    /// Creates a new event envelope stamped with [`PROTOCOL_VERSION`] and current UTC time.
    pub fn new(seq: u64, kind: impl Into<String>, payload: serde_json::Value) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            seq,
            kind: kind.into(),
            payload,
            timestamp: Utc::now(),
        }
    }
}

/// Handshake payload returned by `daemon.handshake` describing daemon readiness and capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonHandshake {
    pub server_version: String,
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub db_ready: bool,
    #[serde(default)]
    pub herdr_reachable: bool,
}

/// Request payload for registering or opening a workspace (`workspace.open`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenWorkspaceRequest {
    pub path: String,
    #[serde(default)]
    pub name: Option<String>,
}

/// Combined adapter capability profile and optional live runtime state for an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveAgentDto {
    pub agent_key: String,
    pub display_name: String,
    #[serde(default)]
    pub pane_id: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default = "default_agent_state")]
    pub state: AgentState,
    pub capabilities: AgentCapabilities,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub live: bool,
}

/// Explicit notification entry for an agent currently waiting on human input or blocked.
///
/// Architectural boundary: observed `blocked` state NEVER authorizes automatic approval;
/// it exists purely to surface actionable notifications to the human operator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedAgentDto {
    pub agent_key: String,
    pub display_name: String,
    pub pane_id: String,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub run_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    pub observed_at: DateTime<Utc>,
}

/// Complete durable + live runtime snapshot used to hydrate or restore UI state after reconnect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeSnapshot {
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    pub generated_at: DateTime<Utc>,
    #[serde(default)]
    pub db_ready: bool,
    #[serde(default)]
    pub herdr_reachable: bool,
    #[serde(default)]
    pub workspaces: Vec<Workspace>,
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default)]
    pub sessions: Vec<AgentSession>,
    #[serde(default)]
    pub agents: Vec<LiveAgentDto>,
    #[serde(default)]
    pub blocked_agents: Vec<BlockedAgentDto>,
    #[serde(default)]
    pub recent_events: Vec<Event>,
}

/// Request payload for submitting a prompt to an agent (`run.submit_prompt`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmitPromptRequest {
    pub workspace_path: String,
    pub agent_key: String,
    pub prompt: String,
    #[serde(default)]
    pub pane_id: Option<String>,
}

/// Request payload for cancelling an active run (`run.cancel`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelRunRequest {
    pub run_id: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Request payload for reading terminal output from a pane (`terminal.read`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadTerminalRequest {
    pub pane_id: String,
    #[serde(default)]
    pub lines: Option<u32>,
}

/// Redacted terminal output returned by `terminal.read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalOutputDto {
    pub pane_id: String,
    pub text: String,
    #[serde(default)]
    pub redacted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_and_response_envelopes_round_trip_and_ignore_unknown_fields() {
        let raw_req = json!({
            "id": "req-1",
            "method": methods::HANDSHAKE,
            "params": {},
            "future_trace_id": "abc-123"
        });
        let req: RequestEnvelope =
            serde_json::from_value(raw_req).expect("deserialize request with unknown field");
        assert_eq!(req.id, "req-1");
        assert_eq!(req.version, PROTOCOL_VERSION);
        assert_eq!(req.method, methods::HANDSHAKE);

        let ok_resp = ResponseEnvelope::ok("req-1", json!({"db_ready": true}));
        let ok_json = serde_json::to_string(&ok_resp).expect("serialize ok response");
        let parsed_ok: ResponseEnvelope =
            serde_json::from_str(&ok_json).expect("deserialize ok response");
        assert_eq!(parsed_ok, ok_resp);

        let raw_err = json!({
            "status": "error",
            "id": "req-2",
            "code": error_codes::METHOD_NOT_FOUND,
            "message": "unknown method",
            "extra_debug_hint": "ignored"
        });
        let parsed_err: ResponseEnvelope =
            serde_json::from_value(raw_err).expect("deserialize error with unknown field");
        match parsed_err {
            ResponseEnvelope::Error {
                id,
                version,
                code,
                message,
            } => {
                assert_eq!(id, "req-2");
                assert_eq!(version, PROTOCOL_VERSION);
                assert_eq!(code, error_codes::METHOD_NOT_FOUND);
                assert_eq!(message, "unknown method");
            }
            other => panic!("expected error envelope, got {other:?}"),
        }
    }

    #[test]
    fn daemon_event_envelope_tolerates_missing_optional_and_extra_fields() {
        let raw = json!({
            "kind": "run.cancelled",
            "timestamp": "2026-11-26T20:00:00Z",
            "unknown_future_field": [1, 2, 3]
        });
        let evt: DaemonEventEnvelope = serde_json::from_value(raw).expect("deserialize event");
        assert_eq!(evt.version, PROTOCOL_VERSION);
        assert_eq!(evt.seq, 0);
        assert_eq!(evt.kind, "run.cancelled");
        assert_eq!(evt.payload, serde_json::Value::Null);
    }

    #[test]
    fn dtos_support_forward_compatibility_with_unknown_fields_and_defaults() {
        let handshake: DaemonHandshake = serde_json::from_value(json!({
            "server_version": "0.1.0",
            "db_ready": true,
            "herdr_reachable": false,
            "experimental_flag": true
        }))
        .expect("deserialize handshake");
        assert_eq!(handshake.protocol_version, PROTOCOL_VERSION);
        assert!(handshake.capabilities.is_empty());
        assert!(handshake.db_ready);
        assert!(!handshake.herdr_reachable);

        let snapshot: RuntimeSnapshot = serde_json::from_value(json!({
            "generated_at": "2026-11-26T20:00:00Z",
            "future_section": {"foo": "bar"}
        }))
        .expect("deserialize minimal snapshot");
        assert_eq!(snapshot.protocol_version, PROTOCOL_VERSION);
        assert!(snapshot.workspaces.is_empty());
        assert!(snapshot.runs.is_empty());
        assert!(snapshot.sessions.is_empty());
        assert!(snapshot.blocked_agents.is_empty());
        assert!(snapshot.recent_events.is_empty());

        let submit: SubmitPromptRequest = serde_json::from_value(json!({
            "workspace_path": "/repo",
            "agent_key": "claude",
            "prompt": "Run tests",
            "future_priority": "high"
        }))
        .expect("deserialize submit prompt");
        assert_eq!(submit.pane_id, None);

        let cancel: CancelRunRequest = serde_json::from_value(json!({
            "run_id": "run-123",
            "future_actor": "ui"
        }))
        .expect("deserialize cancel run");
        assert_eq!(cancel.reason, None);

        let read_req: ReadTerminalRequest = serde_json::from_value(json!({
            "pane_id": "pane-1",
            "future_mode": "raw"
        }))
        .expect("deserialize read terminal");
        assert_eq!(read_req.lines, None);

        let term_out: TerminalOutputDto = serde_json::from_value(json!({
            "pane_id": "pane-1",
            "text": "ok",
            "future_checksum": "deadbeef"
        }))
        .expect("deserialize terminal output");
        assert!(!term_out.redacted);
    }
}
