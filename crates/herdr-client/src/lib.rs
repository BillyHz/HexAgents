//! Cross-platform async client for the Herdr local terminal runtime socket API.
//!
//! This crate intentionally has zero dependencies on Tauri, React, or terminal UI
//! crates so it can be shared by the HexAgents CLI, daemon, and desktop backend.

pub mod client;
pub mod discovery;
pub mod error;
pub mod protocol;
pub mod transport;

pub use client::{EventStream, HerdrClient};
pub use discovery::{
    DEFAULT_HERDR_BIN, ENV_HERDR_BIN, ENV_HERDR_SOCKET, HerdrCliStatus, HerdrDiscovery,
    default_socket_path, parse_status_output, resolve_binary_name,
};
pub use error::{HerdrError, Result};
pub use protocol::{
    AgentInfo, AgentSessionInfo, AgentStatus, EventsSubscribeParams, HerdrEvent,
    MIN_SUPPORTED_PROTOCOL_VERSION, PaneAgentDetectedEvent, PaneAgentStatusChangedEvent, PaneInfo,
    PaneOutputChangedEvent, PaneOutputMatchedEvent, PaneReadParams, PaneReadResult, PongResult,
    ReadFormat, ReadSource, ServerCapabilities, SessionSnapshot, Subscription,
    TARGET_PROTOCOL_VERSION, TabInfo, WireEventEnvelope, WorkspaceInfo,
};
