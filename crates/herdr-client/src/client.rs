use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::discovery::HerdrDiscovery;
use crate::error::{HerdrError, Result};
use crate::protocol::{
    AgentInfo, AgentListResponse, AgentPromptParams, AgentPromptedResult, AgentStartParams,
    AgentStartedResult, EmptyParams, EventsSubscribeParams, HerdrEvent,
    MIN_SUPPORTED_PROTOCOL_VERSION, PaneInfo, PaneInfoResponse, PaneListParams, PaneListResponse,
    PaneReadParams, PaneReadResponse, PaneReadResult, PaneSendInputParams, PaneSendKeysParams,
    PaneSendTextParams, PaneSplitParams, PongResult, RequestEnvelope, SessionSnapshot,
    SessionSnapshotResponse, Subscription, WireEventEnvelope, WireResponse, WorkspaceCreateParams,
    WorkspaceCreatedResult, WorkspaceInfo, WorkspaceListResponse,
};
use crate::transport::LineTransport;

/// Async client for the Herdr local socket JSON protocol (protocol v22).
pub struct HerdrClient {
    socket_path: PathBuf,
    transport: LineTransport,
    next_id: u64,
}

impl HerdrClient {
    /// Connects to a Herdr server listening at `socket_path`.
    pub async fn connect(socket_path: impl Into<PathBuf>) -> Result<Self> {
        let socket_path = socket_path.into();
        let transport = LineTransport::connect(&socket_path).await?;
        Ok(Self {
            socket_path,
            transport,
            next_id: 1,
        })
    }

    /// Discovers the local Herdr socket path and connects to it.
    pub async fn connect_default() -> Result<Self> {
        let discovery = HerdrDiscovery::from_env();
        let socket_path = discovery.resolve_socket_path().await?;
        Self::connect(socket_path).await
    }

    /// Returns the local socket path associated with this connection.
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Sends a raw request and returns the raw `result` JSON value after validating
    /// the request ID and mapping Herdr protocol errors.
    pub async fn call_raw<P: Serialize>(
        &mut self,
        method: &'static str,
        params: P,
    ) -> Result<serde_json::Value> {
        let id = format!("hex-{}", self.next_id);
        self.next_id += 1;

        let envelope = RequestEnvelope {
            id: id.clone(),
            method,
            params,
        };
        let payload = serde_json::to_string(&envelope)?;
        self.transport.send_line(&payload).await?;

        let line = self
            .transport
            .recv_line()
            .await?
            .ok_or(HerdrError::StreamClosed)?;
        let response: WireResponse = serde_json::from_str(&line)?;

        match response {
            WireResponse::Success(ok) => {
                if ok.id != id {
                    return Err(HerdrError::RequestIdMismatch {
                        expected: id,
                        actual: ok.id,
                    });
                }
                Ok(ok.result)
            }
            WireResponse::Error(err) => Err(HerdrError::ProtocolError {
                code: err.error.code,
                message: err.error.message,
            }),
        }
    }

    /// Sends a typed request and validates the expected `result.type` tag before
    /// deserializing into `R`.
    async fn call_typed<P: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &'static str,
        params: P,
        expected_type: &'static str,
    ) -> Result<R> {
        let result = self.call_raw(method, params).await?;
        let actual_type = result
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("<missing>");
        if actual_type != expected_type {
            return Err(HerdrError::UnexpectedResponse {
                expected: expected_type,
                actual: actual_type.to_string(),
            });
        }
        Ok(serde_json::from_value(result)?)
    }

    /// Executes `ping` and returns server version, protocol number, and capabilities.
    pub async fn ping(&mut self) -> Result<PongResult> {
        self.call_typed("ping", EmptyParams::default(), "pong")
            .await
    }

    /// Executes `ping` and verifies that the server protocol meets the minimum
    /// supported protocol version.
    pub async fn negotiate(&mut self) -> Result<PongResult> {
        let pong = self.ping().await?;
        if pong.protocol < MIN_SUPPORTED_PROTOCOL_VERSION {
            return Err(HerdrError::UnsupportedProtocol {
                server_protocol: pong.protocol,
                min_supported: MIN_SUPPORTED_PROTOCOL_VERSION,
            });
        }
        Ok(pong)
    }

    /// Retrieves a complete runtime snapshot (`session.snapshot`).
    pub async fn snapshot(&mut self) -> Result<SessionSnapshot> {
        let response: SessionSnapshotResponse = self
            .call_typed(
                "session.snapshot",
                EmptyParams::default(),
                "session_snapshot",
            )
            .await?;
        Ok(response.snapshot)
    }

    /// Lists active workspaces (`workspace.list`).
    pub async fn list_workspaces(&mut self) -> Result<Vec<WorkspaceInfo>> {
        let response: WorkspaceListResponse = self
            .call_typed("workspace.list", EmptyParams::default(), "workspace_list")
            .await?;
        Ok(response.workspaces)
    }

    /// Lists panes, optionally filtered by `workspace_id` (`pane.list`).
    pub async fn list_panes(&mut self, workspace_id: Option<String>) -> Result<Vec<PaneInfo>> {
        let response: PaneListResponse = self
            .call_typed("pane.list", PaneListParams { workspace_id }, "pane_list")
            .await?;
        Ok(response.panes)
    }

    /// Lists detected agents (`agent.list`).
    pub async fn list_agents(&mut self) -> Result<Vec<AgentInfo>> {
        let response: AgentListResponse = self
            .call_typed("agent.list", EmptyParams::default(), "agent_list")
            .await?;
        Ok(response.agents)
    }

    /// Creates a new Herdr workspace with an initial tab and root pane (`workspace.create`).
    pub async fn create_workspace(
        &mut self,
        params: WorkspaceCreateParams,
    ) -> Result<WorkspaceCreatedResult> {
        self.call_typed("workspace.create", params, "workspace_created")
            .await
    }

    /// Splits an existing pane to create a new pane (`pane.split`).
    pub async fn split_pane(&mut self, params: PaneSplitParams) -> Result<PaneInfo> {
        let response: PaneInfoResponse = self.call_typed("pane.split", params, "pane_info").await?;
        Ok(response.pane)
    }

    /// Starts a named agent in an existing Herdr pane (`agent.start`).
    pub async fn start_agent(&mut self, params: AgentStartParams) -> Result<AgentStartedResult> {
        self.call_typed("agent.start", params, "agent_started")
            .await
    }

    /// Sends a prompt directly to a Herdr-managed agent target (`agent.prompt`).
    pub async fn prompt_agent(&mut self, params: AgentPromptParams) -> Result<AgentPromptedResult> {
        self.call_typed("agent.prompt", params, "agent_prompted")
            .await
    }

    /// Sends literal text to a pane (`pane.send_text`).
    pub async fn send_text(
        &mut self,
        pane_id: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<()> {
        let result = self
            .call_raw(
                "pane.send_text",
                PaneSendTextParams {
                    pane_id: pane_id.into(),
                    text: text.into(),
                },
            )
            .await?;
        expect_result_type(&result, "ok")
    }

    /// Sends key names to a pane (`pane.send_keys`).
    pub async fn send_keys(&mut self, pane_id: impl Into<String>, keys: Vec<String>) -> Result<()> {
        let result = self
            .call_raw(
                "pane.send_keys",
                PaneSendKeysParams {
                    pane_id: pane_id.into(),
                    keys,
                },
            )
            .await?;
        expect_result_type(&result, "ok")
    }

    /// Sends text and/or key names to a pane in a single operation (`pane.send_input`).
    pub async fn send_input(
        &mut self,
        pane_id: impl Into<String>,
        text: Option<String>,
        keys: Option<Vec<String>>,
    ) -> Result<()> {
        if text.is_none() && keys.as_ref().is_none_or(Vec::is_empty) {
            return Err(HerdrError::InvalidInput(
                "send_input requires at least text or keys".to_string(),
            ));
        }

        let result = self
            .call_raw(
                "pane.send_input",
                PaneSendInputParams {
                    pane_id: pane_id.into(),
                    text,
                    keys,
                },
            )
            .await?;
        expect_result_type(&result, "ok")
    }

    /// Reads terminal output from a pane (`pane.read`).
    pub async fn read_pane_output(&mut self, params: PaneReadParams) -> Result<PaneReadResult> {
        let response: PaneReadResponse = self.call_typed("pane.read", params, "pane_read").await?;
        Ok(response.read)
    }

    /// Transitions this connection into an event subscription stream (`events.subscribe`).
    ///
    /// Consumes `self` because once subscribed, the Herdr socket pushes newline-delimited
    /// event envelopes until the connection is closed.
    pub async fn subscribe(mut self, subscriptions: Vec<Subscription>) -> Result<EventStream> {
        if subscriptions.is_empty() {
            return Err(HerdrError::InvalidInput(
                "subscribe requires at least one subscription entry".to_string(),
            ));
        }

        let result = self
            .call_raw("events.subscribe", EventsSubscribeParams { subscriptions })
            .await?;
        expect_result_type(&result, "subscription_started")?;

        Ok(EventStream {
            transport: self.transport,
        })
    }
}

/// Active Herdr event subscription stream.
pub struct EventStream {
    transport: LineTransport,
}

impl EventStream {
    /// Reads the next raw event envelope from the stream, or `Ok(None)` on EOF.
    pub async fn next_raw_event(&mut self) -> Result<Option<WireEventEnvelope>> {
        let Some(line) = self.transport.recv_line().await? else {
            return Ok(None);
        };
        let envelope: WireEventEnvelope = serde_json::from_str(&line)?;
        Ok(Some(envelope))
    }

    /// Reads and normalizes the next typed [`HerdrEvent`], or `Ok(None)` on EOF.
    pub async fn next_event(&mut self) -> Result<Option<HerdrEvent>> {
        let Some(raw) = self.next_raw_event().await? else {
            return Ok(None);
        };
        Ok(Some(raw.into_typed()))
    }
}

fn expect_result_type(result: &serde_json::Value, expected: &'static str) -> Result<()> {
    let actual = result
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("<missing>");
    if actual != expected {
        return Err(HerdrError::UnexpectedResponse {
            expected,
            actual: actual.to_string(),
        });
    }
    Ok(())
}
