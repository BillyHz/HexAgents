use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Herdr socket protocol version targeted by this client.
pub const TARGET_PROTOCOL_VERSION: u32 = 22;

/// Minimum Herdr socket protocol version supported by this client.
pub const MIN_SUPPORTED_PROTOCOL_VERSION: u32 = 22;

/// Observed agent state reported by Herdr.
///
/// Unknown values are preserved in [`AgentStatus::Unknown`] rather than failing
/// deserialization or panicking, ensuring forward compatibility with future
/// Herdr protocol updates.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AgentStatus {
    Idle,
    Working,
    Blocked,
    Done,
    Unknown(String),
}

impl AgentStatus {
    /// Returns the wire string representation of this status.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Unknown(raw) if !raw.is_empty() => raw.as_str(),
            Self::Unknown(_) => "unknown",
        }
    }
}

impl fmt::Display for AgentStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for AgentStatus {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for AgentStatus {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Ok(match raw.as_str() {
            "idle" => Self::Idle,
            "working" => Self::Working,
            "blocked" => Self::Blocked,
            "done" => Self::Done,
            _ => Self::Unknown(raw),
        })
    }
}

/// Outbound JSON-RPC-like request envelope defined by Herdr protocol v22.
#[derive(Debug, Clone, Serialize)]
pub struct RequestEnvelope<P: Serialize> {
    pub id: String,
    pub method: &'static str,
    pub params: P,
}

/// Empty parameter object (`{}`) used by methods such as `ping` and `session.snapshot`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct EmptyParams {}

/// Parameters for `pane.list`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PaneListParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
}

/// Parameters for `workspace.create`.
#[derive(Debug, Clone, Default, Serialize)]
pub struct WorkspaceCreateParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    pub focus: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_workspace_id: Option<String>,
}

/// Split direction for `pane.split`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDirection {
    Right,
    Down,
}

/// Parameters for `pane.split`.
#[derive(Debug, Clone, Serialize)]
pub struct PaneSplitParams {
    pub direction: SplitDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    pub focus: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ratio: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_pane_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
}

/// Parameters for `agent.start`.
#[derive(Debug, Clone, Serialize)]
pub struct AgentStartParams {
    pub name: String,
    pub kind: String,
    pub pane_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// Parameters for `agent.prompt`.
#[derive(Debug, Clone, Serialize)]
pub struct AgentPromptParams {
    pub target: String,
    pub text: String,
}

/// Parameters for `pane.send_text`.
#[derive(Debug, Clone, Serialize)]
pub struct PaneSendTextParams {
    pub pane_id: String,
    pub text: String,
}

/// Parameters for `pane.send_keys`.
#[derive(Debug, Clone, Serialize)]
pub struct PaneSendKeysParams {
    pub pane_id: String,
    pub keys: Vec<String>,
}

/// Parameters for `pane.send_input`.
#[derive(Debug, Clone, Serialize)]
pub struct PaneSendInputParams {
    pub pane_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<Vec<String>>,
}

/// Source buffer selector for `pane.read`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadSource {
    Visible,
    #[default]
    Recent,
    RecentUnwrapped,
    Detection,
}

/// Output format selector for `pane.read`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadFormat {
    #[default]
    Text,
    Ansi,
}

/// Parameters for `pane.read`.
#[derive(Debug, Clone, Serialize)]
pub struct PaneReadParams {
    pub pane_id: String,
    pub source: ReadSource,
    pub format: ReadFormat,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    pub strip_ansi: bool,
}

impl PaneReadParams {
    /// Creates default text-mode parameters for reading recent output from `pane_id`.
    pub fn recent_text(pane_id: impl Into<String>, lines: Option<u32>) -> Self {
        Self {
            pane_id: pane_id.into(),
            source: ReadSource::Recent,
            format: ReadFormat::Text,
            lines,
            strip_ansi: true,
        }
    }
}

/// Parameters for `events.subscribe`.
#[derive(Debug, Clone, Serialize)]
pub struct EventsSubscribeParams {
    pub subscriptions: Vec<Subscription>,
}

/// Subscription filter entries accepted by `events.subscribe` in Herdr protocol v22.
///
/// Note: In Herdr protocol v22, `pane.agent_status_changed`, `pane.scroll_changed`,
/// and `pane.output_matched` are per-pane subscriptions and require `pane_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Subscription {
    #[serde(rename = "workspace.created")]
    WorkspaceCreated,
    #[serde(rename = "workspace.updated")]
    WorkspaceUpdated,
    #[serde(rename = "workspace.metadata_updated")]
    WorkspaceMetadataUpdated,
    #[serde(rename = "workspace.renamed")]
    WorkspaceRenamed,
    #[serde(rename = "workspace.moved")]
    WorkspaceMoved,
    #[serde(rename = "workspace.reordered")]
    WorkspaceReordered,
    #[serde(rename = "workspace.closed")]
    WorkspaceClosed,
    #[serde(rename = "workspace.focused")]
    WorkspaceFocused,
    #[serde(rename = "tab.created")]
    TabCreated,
    #[serde(rename = "tab.closed")]
    TabClosed,
    #[serde(rename = "tab.focused")]
    TabFocused,
    #[serde(rename = "tab.renamed")]
    TabRenamed,
    #[serde(rename = "tab.moved")]
    TabMoved,
    #[serde(rename = "pane.created")]
    PaneCreated,
    #[serde(rename = "pane.closed")]
    PaneClosed,
    #[serde(rename = "pane.updated")]
    PaneUpdated,
    #[serde(rename = "pane.focused")]
    PaneFocused,
    #[serde(rename = "pane.moved")]
    PaneMoved,
    #[serde(rename = "pane.exited")]
    PaneExited,
    #[serde(rename = "pane.agent_detected")]
    PaneAgentDetected,
    #[serde(rename = "pane.agent_status_changed")]
    PaneAgentStatusChanged { pane_id: String },
    #[serde(rename = "pane.scroll_changed")]
    PaneScrollChanged { pane_id: String },
    #[serde(rename = "pane.output_matched")]
    PaneOutputMatched {
        pane_id: String,
        source: ReadSource,
        #[serde(rename = "match")]
        pattern: String,
    },
    #[serde(rename = "layout.updated")]
    LayoutUpdated,
}

impl Subscription {
    /// Returns the default global workspace/tab/pane lifecycle subscriptions.
    pub fn default_global_events() -> Vec<Self> {
        vec![
            Self::WorkspaceCreated,
            Self::WorkspaceUpdated,
            Self::WorkspaceClosed,
            Self::WorkspaceFocused,
            Self::TabCreated,
            Self::TabClosed,
            Self::TabFocused,
            Self::PaneCreated,
            Self::PaneClosed,
            Self::PaneUpdated,
            Self::PaneFocused,
            Self::PaneMoved,
            Self::PaneExited,
            Self::PaneAgentDetected,
        ]
    }
}

/// Raw wire response envelope for a single request.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum WireResponse {
    Success(SuccessResponse),
    Error(ErrorResponse),
}

/// Success response envelope (`{ "id": "...", "result": { ... } }`).
#[derive(Debug, Clone, Deserialize)]
pub struct SuccessResponse {
    pub id: String,
    pub result: serde_json::Value,
}

/// Error response envelope (`{ "id": "...", "error": { "code": "...", "message": "..." } }`).
#[derive(Debug, Clone, Deserialize)]
pub struct ErrorResponse {
    pub id: String,
    pub error: ErrorBody,
}

/// Structured error body returned by Herdr.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ErrorBody {
    pub code: String,
    pub message: String,
}

/// Server capability flags advertised in `ping` (`pong` result).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerCapabilities {
    #[serde(default)]
    pub live_handoff: bool,
    #[serde(default)]
    pub detached_server_daemon: bool,
    #[serde(default)]
    pub endpoint_protocol_generation: Option<u32>,
    #[serde(default)]
    pub health_check: bool,
    #[serde(default)]
    pub ssh_agent_registration: bool,
    #[serde(default)]
    pub surface_interest: bool,
}

/// Result payload of `ping` (`result.type == "pong"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PongResult {
    pub version: String,
    pub protocol: u32,
    #[serde(default)]
    pub capabilities: ServerCapabilities,
}

/// Full runtime snapshot returned by `session.snapshot`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub version: String,
    pub protocol: u32,
    #[serde(default)]
    pub workspaces: Vec<WorkspaceInfo>,
    #[serde(default)]
    pub tabs: Vec<TabInfo>,
    #[serde(default)]
    pub panes: Vec<PaneInfo>,
    #[serde(default)]
    pub agents: Vec<AgentInfo>,
    #[serde(default)]
    pub layouts: Vec<serde_json::Value>,
    #[serde(default)]
    pub focused_workspace_id: Option<String>,
    #[serde(default)]
    pub focused_tab_id: Option<String>,
    #[serde(default)]
    pub focused_pane_id: Option<String>,
}

/// Workspace entry inside `SessionSnapshot` or `workspace.list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub workspace_id: String,
    pub number: u32,
    pub label: String,
    pub focused: bool,
    pub pane_count: u32,
    pub tab_count: u32,
    pub active_tab_id: String,
    pub agent_status: AgentStatus,
    #[serde(default)]
    pub tokens: BTreeMap<String, String>,
    #[serde(default)]
    pub worktree: Option<serde_json::Value>,
}

/// Tab entry inside `SessionSnapshot` or `tab.list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TabInfo {
    pub tab_id: String,
    pub workspace_id: String,
    pub number: u32,
    pub label: String,
    pub focused: bool,
    pub pane_count: u32,
    pub agent_status: AgentStatus,
}

/// Agent session reference attached to a pane or agent record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSessionInfo {
    pub source: String,
    pub agent: String,
    pub kind: String,
    pub value: String,
}

/// Pane entry inside `SessionSnapshot` or `pane.list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaneInfo {
    pub pane_id: String,
    pub terminal_id: String,
    pub workspace_id: String,
    pub tab_id: String,
    pub focused: bool,
    pub agent_status: AgentStatus,
    pub revision: u64,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub display_agent: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub terminal_title: Option<String>,
    #[serde(default)]
    pub terminal_title_stripped: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub foreground_cwd: Option<String>,
    #[serde(default)]
    pub agent_session: Option<AgentSessionInfo>,
    #[serde(default)]
    pub restore_error: Option<String>,
    #[serde(default)]
    pub state_labels: BTreeMap<String, String>,
    #[serde(default)]
    pub tokens: BTreeMap<String, String>,
}

/// Detected agent entry inside `SessionSnapshot` or `agent.list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentInfo {
    pub terminal_id: String,
    pub pane_id: String,
    pub workspace_id: String,
    pub tab_id: String,
    pub focused: bool,
    pub agent_status: AgentStatus,
    pub revision: u64,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub display_agent: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub terminal_title: Option<String>,
    #[serde(default)]
    pub terminal_title_stripped: Option<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub foreground_cwd: Option<String>,
    #[serde(default)]
    pub agent_session: Option<AgentSessionInfo>,
    #[serde(default)]
    pub interactive_ready: bool,
    #[serde(default)]
    pub launch_pending: bool,
    #[serde(default)]
    pub screen_detection_skipped: bool,
    #[serde(default)]
    pub state_change_seq: u64,
    #[serde(default)]
    pub completion_seq: Option<u64>,
    #[serde(default)]
    pub state_labels: BTreeMap<String, String>,
    #[serde(default)]
    pub tokens: BTreeMap<String, String>,
}

/// Output payload returned by `pane.read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneReadResult {
    pub pane_id: String,
    pub workspace_id: String,
    pub tab_id: String,
    pub source: ReadSource,
    pub format: ReadFormat,
    pub text: String,
    pub revision: u64,
    pub truncated: bool,
}

/// Wrapper for `session.snapshot` response result.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct SessionSnapshotResponse {
    pub snapshot: SessionSnapshot,
}

/// Wrapper for `workspace.list` response result.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct WorkspaceListResponse {
    pub workspaces: Vec<WorkspaceInfo>,
}

/// Wrapper for `pane.list` response result.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PaneListResponse {
    pub panes: Vec<PaneInfo>,
}

/// Wrapper for `agent.list` response result.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct AgentListResponse {
    pub agents: Vec<AgentInfo>,
}

/// Wrapper for `pane.read` response result.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PaneReadResponse {
    pub read: PaneReadResult,
}

/// Result payload returned by `workspace.create` (`result.type == "workspace_created"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceCreatedResult {
    pub workspace: WorkspaceInfo,
    pub tab: TabInfo,
    pub root_pane: PaneInfo,
}

/// Wrapper for `pane.split` response result (`result.type == "pane_info"`).
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PaneInfoResponse {
    pub pane: PaneInfo,
}

/// Result payload returned by `agent.start` (`result.type == "agent_started"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStartedResult {
    pub agent: AgentInfo,
    #[serde(default)]
    pub argv: Vec<String>,
}

/// Result payload returned by `agent.prompt` (`result.type == "agent_prompted"`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentPromptedResult {
    pub agent: AgentInfo,
}

/// Raw wire envelope emitted on a subscribed connection.
///
/// Handles both Herdr `EventEnvelope` (snake_case `event` names) and
/// `SubscriptionEventEnvelope` (dot-separated `event` names such as
/// `pane.agent_status_changed`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WireEventEnvelope {
    pub event: String,
    pub data: serde_json::Value,
}

/// Payload for `pane.agent_status_changed` / `pane_agent_status_changed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaneAgentStatusChangedEvent {
    pub pane_id: String,
    pub workspace_id: String,
    pub agent_status: AgentStatus,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub display_agent: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub state_labels: BTreeMap<String, String>,
}

/// Payload for `pane_agent_detected`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaneAgentDetectedEvent {
    pub pane_id: String,
    pub workspace_id: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub final_status: Option<AgentStatus>,
    #[serde(default)]
    pub released: bool,
}

/// Payload for `pane_output_changed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaneOutputChangedEvent {
    pub pane_id: String,
    pub workspace_id: String,
    pub revision: u64,
}

/// Payload for `pane.output_matched`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaneOutputMatchedEvent {
    pub pane_id: String,
    pub matched_line: String,
    pub read: PaneReadResult,
}

/// Typed Herdr runtime event normalized across `EventEnvelope` and `SubscriptionEventEnvelope`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HerdrEvent {
    WorkspaceCreated {
        workspace: Box<WorkspaceInfo>,
    },
    WorkspaceUpdated {
        workspace: Box<WorkspaceInfo>,
    },
    WorkspaceClosed {
        workspace_id: String,
    },
    WorkspaceFocused {
        workspace_id: String,
    },
    PaneCreated {
        pane: Box<PaneInfo>,
    },
    PaneUpdated {
        pane: Box<PaneInfo>,
    },
    PaneClosed {
        pane_id: String,
        workspace_id: String,
    },
    PaneFocused {
        pane_id: String,
        workspace_id: String,
    },
    PaneExited {
        pane_id: String,
        workspace_id: String,
    },
    PaneOutputChanged(PaneOutputChangedEvent),
    PaneAgentDetected(PaneAgentDetectedEvent),
    PaneAgentStatusChanged(PaneAgentStatusChangedEvent),
    PaneOutputMatched(Box<PaneOutputMatchedEvent>),
    Unknown {
        event: String,
        data: serde_json::Value,
    },
}

#[derive(Deserialize)]
struct WorkspacePayload {
    workspace: WorkspaceInfo,
}

#[derive(Deserialize)]
struct WorkspaceIdPayload {
    workspace_id: String,
}

#[derive(Deserialize)]
struct PanePayload {
    pane: PaneInfo,
}

#[derive(Deserialize)]
struct PaneWorkspaceIdPayload {
    pane_id: String,
    workspace_id: String,
}

impl WireEventEnvelope {
    /// Converts the raw wire envelope into a typed [`HerdrEvent`].
    ///
    /// Unknown or malformed event payloads degrade gracefully into [`HerdrEvent::Unknown`]
    /// so long-lived event streams never crash on protocol additions.
    pub fn into_typed(self) -> HerdrEvent {
        let WireEventEnvelope { event, data } = self;
        match event.as_str() {
            "workspace_created" => serde_json::from_value::<WorkspacePayload>(data.clone())
                .map(|p| HerdrEvent::WorkspaceCreated {
                    workspace: Box::new(p.workspace),
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "workspace_updated" | "workspace_metadata_updated" => {
                serde_json::from_value::<WorkspacePayload>(data.clone())
                    .map(|p| HerdrEvent::WorkspaceUpdated {
                        workspace: Box::new(p.workspace),
                    })
                    .unwrap_or(HerdrEvent::Unknown { event, data })
            }
            "workspace_closed" => serde_json::from_value::<WorkspaceIdPayload>(data.clone())
                .map(|p| HerdrEvent::WorkspaceClosed {
                    workspace_id: p.workspace_id,
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "workspace_focused" => serde_json::from_value::<WorkspaceIdPayload>(data.clone())
                .map(|p| HerdrEvent::WorkspaceFocused {
                    workspace_id: p.workspace_id,
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_created" => serde_json::from_value::<PanePayload>(data.clone())
                .map(|p| HerdrEvent::PaneCreated {
                    pane: Box::new(p.pane),
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_updated" => serde_json::from_value::<PanePayload>(data.clone())
                .map(|p| HerdrEvent::PaneUpdated {
                    pane: Box::new(p.pane),
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_closed" => serde_json::from_value::<PaneWorkspaceIdPayload>(data.clone())
                .map(|p| HerdrEvent::PaneClosed {
                    pane_id: p.pane_id,
                    workspace_id: p.workspace_id,
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_focused" => serde_json::from_value::<PaneWorkspaceIdPayload>(data.clone())
                .map(|p| HerdrEvent::PaneFocused {
                    pane_id: p.pane_id,
                    workspace_id: p.workspace_id,
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_exited" => serde_json::from_value::<PaneWorkspaceIdPayload>(data.clone())
                .map(|p| HerdrEvent::PaneExited {
                    pane_id: p.pane_id,
                    workspace_id: p.workspace_id,
                })
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_output_changed" => serde_json::from_value::<PaneOutputChangedEvent>(data.clone())
                .map(HerdrEvent::PaneOutputChanged)
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_agent_detected" => serde_json::from_value::<PaneAgentDetectedEvent>(data.clone())
                .map(HerdrEvent::PaneAgentDetected)
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            "pane_agent_status_changed" | "pane.agent_status_changed" => {
                serde_json::from_value::<PaneAgentStatusChangedEvent>(data.clone())
                    .map(HerdrEvent::PaneAgentStatusChanged)
                    .unwrap_or(HerdrEvent::Unknown { event, data })
            }
            "pane.output_matched" => serde_json::from_value::<PaneOutputMatchedEvent>(data.clone())
                .map(|ev| HerdrEvent::PaneOutputMatched(Box::new(ev)))
                .unwrap_or(HerdrEvent::Unknown { event, data }),
            _ => HerdrEvent::Unknown { event, data },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn schema_fixture_matches_target_protocol_and_methods() {
        let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("fixtures")
            .join("herdr")
            .join("schema-v0.9.3-p22.json");
        let raw = std::fs::read_to_string(&fixture_path)
            .expect("schema-v0.9.3-p22.json fixture must exist");
        let doc: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON fixture");

        assert_eq!(
            doc["protocol"].as_u64(),
            Some(TARGET_PROTOCOL_VERSION as u64)
        );
        assert_eq!(doc["schema_version"].as_u64(), Some(1));

        let methods: Vec<&str> = doc["schemas"]["request"]["oneOf"]
            .as_array()
            .expect("request.oneOf array")
            .iter()
            .filter_map(|entry| entry["properties"]["method"]["const"].as_str())
            .collect();

        for required in [
            "ping",
            "session.snapshot",
            "workspace.list",
            "pane.list",
            "agent.list",
            "events.subscribe",
            "pane.send_text",
            "pane.send_keys",
            "pane.send_input",
            "pane.read",
        ] {
            assert!(
                methods.contains(&required),
                "expected Herdr method '{required}' in schema fixture"
            );
        }
    }

    #[test]
    fn agent_status_handles_known_and_unknown_values_without_panic() {
        assert_eq!(
            serde_json::from_str::<AgentStatus>(r#""idle""#).unwrap(),
            AgentStatus::Idle
        );
        assert_eq!(
            serde_json::from_str::<AgentStatus>(r#""working""#).unwrap(),
            AgentStatus::Working
        );
        assert_eq!(
            serde_json::from_str::<AgentStatus>(r#""blocked""#).unwrap(),
            AgentStatus::Blocked
        );
        assert_eq!(
            serde_json::from_str::<AgentStatus>(r#""done""#).unwrap(),
            AgentStatus::Done
        );
        assert_eq!(
            serde_json::from_str::<AgentStatus>(r#""unknown""#).unwrap(),
            AgentStatus::Unknown("unknown".to_string())
        );
        assert_eq!(
            serde_json::from_str::<AgentStatus>(r#""awaiting_approval_v2""#).unwrap(),
            AgentStatus::Unknown("awaiting_approval_v2".to_string())
        );
    }

    #[test]
    fn deserializes_pong_and_ignores_unknown_fields() {
        let json = r#"{
            "id": "req-1",
            "result": {
                "type": "pong",
                "version": "0.9.3",
                "protocol": 22,
                "capabilities": {
                    "live_handoff": true,
                    "detached_server_daemon": true,
                    "endpoint_protocol_generation": 1,
                    "health_check": true,
                    "future_flag": true
                },
                "extra_unmodeled_field": "ignored"
            }
        }"#;

        let resp: WireResponse = serde_json::from_str(json).unwrap();
        let WireResponse::Success(ok) = resp else {
            panic!("expected success response");
        };
        let pong: PongResult = serde_json::from_value(ok.result).unwrap();
        assert_eq!(pong.version, "0.9.3");
        assert_eq!(pong.protocol, 22);
        assert!(pong.capabilities.live_handoff);
        assert!(pong.capabilities.detached_server_daemon);
        assert_eq!(pong.capabilities.endpoint_protocol_generation, Some(1));
    }

    #[test]
    fn deserializes_error_response() {
        let json = r#"{
            "id": "req-2",
            "error": {
                "code": "pane_not_found",
                "message": "Pane 'p-99' does not exist"
            }
        }"#;

        let resp: WireResponse = serde_json::from_str(json).unwrap();
        let WireResponse::Error(err) = resp else {
            panic!("expected error response");
        };
        assert_eq!(err.id, "req-2");
        assert_eq!(err.error.code, "pane_not_found");
    }

    #[test]
    fn deserializes_snapshot_and_unknown_agent_state() {
        let json = r#"{
            "type": "session_snapshot",
            "snapshot": {
                "version": "0.9.3",
                "protocol": 22,
                "workspaces": [{
                    "workspace_id": "ws-1",
                    "number": 1,
                    "label": "HexAgents",
                    "focused": true,
                    "pane_count": 1,
                    "tab_count": 1,
                    "active_tab_id": "tab-1",
                    "agent_status": "working",
                    "future_ws_field": 123
                }],
                "tabs": [{
                    "tab_id": "tab-1",
                    "workspace_id": "ws-1",
                    "number": 1,
                    "label": "main",
                    "focused": true,
                    "pane_count": 1,
                    "agent_status": "working"
                }],
                "panes": [{
                    "pane_id": "pane-1",
                    "terminal_id": "term-1",
                    "workspace_id": "ws-1",
                    "tab_id": "tab-1",
                    "focused": true,
                    "agent_status": "blocked",
                    "revision": 7,
                    "agent": "claude",
                    "cwd": "C:\\Proyectos\\HexAgents"
                }],
                "agents": [{
                    "terminal_id": "term-1",
                    "pane_id": "pane-1",
                    "workspace_id": "ws-1",
                    "tab_id": "tab-1",
                    "focused": true,
                    "agent_status": "custom_future_state",
                    "revision": 7,
                    "agent": "claude",
                    "interactive_ready": true
                }],
                "layouts": [],
                "focused_workspace_id": "ws-1",
                "focused_tab_id": "tab-1",
                "focused_pane_id": "pane-1"
            }
        }"#;

        let parsed: SessionSnapshotResponse = serde_json::from_str(json).unwrap();
        assert_eq!(parsed.snapshot.workspaces.len(), 1);
        assert_eq!(parsed.snapshot.panes[0].agent_status, AgentStatus::Blocked);
        assert_eq!(
            parsed.snapshot.agents[0].agent_status,
            AgentStatus::Unknown("custom_future_state".to_string())
        );
    }

    #[test]
    fn normalizes_both_event_and_subscription_event_envelopes() {
        let sub_json = r#"{
            "event": "pane.agent_status_changed",
            "data": {
                "pane_id": "pane-1",
                "workspace_id": "ws-1",
                "agent_status": "working",
                "agent": "codex"
            }
        }"#;
        let sub_ev = serde_json::from_str::<WireEventEnvelope>(sub_json)
            .unwrap()
            .into_typed();
        assert!(matches!(
            sub_ev,
            HerdrEvent::PaneAgentStatusChanged(PaneAgentStatusChangedEvent {
                agent_status: AgentStatus::Working,
                ..
            })
        ));

        let unknown_json = r#"{
            "event": "future.new_event",
            "data": { "foo": "bar" }
        }"#;
        let unknown_ev = serde_json::from_str::<WireEventEnvelope>(unknown_json)
            .unwrap()
            .into_typed();
        assert!(matches!(
            unknown_ev,
            HerdrEvent::Unknown { ref event, .. } if event == "future.new_event"
        ));
    }
}
