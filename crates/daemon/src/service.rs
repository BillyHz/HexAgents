use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use herdr_client::{AgentInfo, AgentPromptParams, AgentStatus, HerdrClient, PaneReadParams};
use hexagents_domain::{
    AgentSession, AgentState, Event, Run, RunStatus, Workspace, builtin_adapter_profiles,
    redact_secrets, resolve_adapter_profile,
};
use hexagents_protocol::{
    BlockedAgentDto, CancelRunRequest, DaemonHandshake, LiveAgentDto, OpenWorkspaceRequest,
    PROTOCOL_VERSION, ReadTerminalRequest, RuntimeSnapshot, SubmitPromptRequest, TerminalOutputDto,
};
use hexagents_storage::{Storage, resolve_db_path};
use serde_json::json;

use crate::error::{DaemonError, Result};

const DEFAULT_SNAPSHOT_RUN_LIMIT: usize = 100;
const DEFAULT_SNAPSHOT_EVENT_LIMIT: usize = 100;

/// Configuration for constructing a [`HexAgentsService`].
#[derive(Debug, Clone)]
pub struct DaemonConfig {
    /// Explicit SQLite database path. When `None` and `in_memory` is `false`,
    /// resolves via `HEXAGENTS_DB_PATH` or the platform default app data path.
    pub db_path: Option<PathBuf>,
    /// When `true`, uses an isolated in-memory SQLite database (intended for tests).
    pub in_memory: bool,
    /// Explicit Herdr local socket path override. When `None`, uses `HerdrDiscovery`.
    pub herdr_socket_path: Option<PathBuf>,
    /// When `false`, skips connecting to the host Herdr daemon (useful for deterministic
    /// offline tests that should not touch a developer's live Herdr session).
    pub herdr_enabled: bool,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            db_path: None,
            in_memory: false,
            herdr_socket_path: None,
            herdr_enabled: true,
        }
    }
}

impl DaemonConfig {
    /// Creates an isolated in-memory configuration with Herdr discovery disabled.
    pub fn in_memory() -> Self {
        Self {
            db_path: None,
            in_memory: true,
            herdr_socket_path: None,
            herdr_enabled: false,
        }
    }

    /// Creates a file-backed configuration targeting `db_path`.
    pub fn with_db_path(db_path: impl Into<PathBuf>) -> Self {
        Self {
            db_path: Some(db_path.into()),
            in_memory: false,
            herdr_socket_path: None,
            herdr_enabled: true,
        }
    }
}

/// Shared application service powering the HexAgents CLI, local IPC daemon, and Tauri shell.
///
/// Architectural boundary: this service has ZERO dependency on Tauri, React, or terminal UI
/// crates, ensuring all clients share one authoritative implementation of persistence,
/// secret redaction, Herdr runtime integration, and human-authority invariants.
pub struct HexAgentsService {
    storage: Arc<Mutex<Storage>>,
    herdr_socket_path: Option<PathBuf>,
    herdr_enabled: bool,
}

impl HexAgentsService {
    /// Opens SQLite storage according to `config` and constructs the shared runtime service.
    pub fn new(config: DaemonConfig) -> Result<Self> {
        let storage = if config.in_memory {
            Storage::open_in_memory()?
        } else {
            let db_path = resolve_db_path(config.db_path);
            Storage::open(db_path)?
        };

        Ok(Self {
            storage: Arc::new(Mutex::new(storage)),
            herdr_socket_path: config.herdr_socket_path,
            herdr_enabled: config.herdr_enabled,
        })
    }

    /// Returns daemon version, protocol version, capabilities, and storage/Herdr readiness.
    pub async fn handshake(&self) -> Result<DaemonHandshake> {
        let db_ready = {
            let guard = self.lock_storage()?;
            guard.health_check()?.ready
        };
        let herdr_reachable = self.probe_herdr().await;

        Ok(DaemonHandshake {
            server_version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: PROTOCOL_VERSION,
            capabilities: vec![
                "workspaces".to_string(),
                "runs".to_string(),
                "agents".to_string(),
                "terminal.read".to_string(),
                "secret_redaction".to_string(),
                "reconnect_snapshot".to_string(),
            ],
            db_ready,
            herdr_reachable,
        })
    }

    /// Builds a complete durable + live runtime snapshot for UI hydration and reconnect recovery.
    pub async fn snapshot(&self) -> Result<RuntimeSnapshot> {
        let (db_ready, workspaces, runs, sessions, recent_events) = {
            let guard = self.lock_storage()?;
            let db_ready = guard.health_check()?.ready;
            let workspaces = guard.list_workspaces()?;
            let runs = guard.list_runs(DEFAULT_SNAPSHOT_RUN_LIMIT)?;

            let mut sessions = Vec::new();
            let mut events_by_seq: BTreeMap<i64, Event> = BTreeMap::new();

            for run in &runs {
                for session in guard.get_sessions_for_run(&run.id)? {
                    sessions.push(session);
                }
                for evt in guard.list_events_for_run(&run.id)? {
                    events_by_seq.insert(evt.seq, evt);
                }
            }

            for ws in &workspaces {
                for evt in guard.list_events_for_workspace(&ws.id, DEFAULT_SNAPSHOT_EVENT_LIMIT)? {
                    events_by_seq.insert(evt.seq, evt);
                }
            }

            let mut recent_events: Vec<Event> = events_by_seq.into_values().collect();
            if recent_events.len() > DEFAULT_SNAPSHOT_EVENT_LIMIT {
                let start = recent_events.len() - DEFAULT_SNAPSHOT_EVENT_LIMIT;
                recent_events = recent_events.split_off(start);
            }

            (db_ready, workspaces, runs, sessions, recent_events)
        };

        let (herdr_reachable, live_herdr_agents) = match self.connect_herdr().await {
            Some(mut client) => match client.list_agents().await {
                Ok(agents) => (true, agents),
                Err(_) => (false, Vec::new()),
            },
            None => (false, Vec::new()),
        };

        let agents = merge_agents(&live_herdr_agents);
        let blocked_agents = collect_blocked_agents(&live_herdr_agents, &sessions);

        Ok(RuntimeSnapshot {
            protocol_version: PROTOCOL_VERSION,
            generated_at: Utc::now(),
            db_ready,
            herdr_reachable,
            workspaces,
            runs,
            sessions,
            agents,
            blocked_agents,
            recent_events,
        })
    }

    /// Registers or updates a workspace in durable SQLite storage and records an audit event.
    pub async fn open_workspace(&self, req: OpenWorkspaceRequest) -> Result<Workspace> {
        let trimmed_path = req.path.trim();
        if trimmed_path.is_empty() {
            return Err(DaemonError::Validation(
                "workspace path must not be empty".to_string(),
            ));
        }

        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| derive_workspace_name(trimmed_path));

        let candidate = Workspace::new(name, trimmed_path, None, None);

        let stored = {
            let mut guard = self.lock_storage()?;
            let ws = guard.upsert_workspace(&candidate)?;
            let event = Event::new(
                Some(ws.id.clone()),
                None,
                None,
                "workspace.opened",
                &json!({
                    "workspace_id": ws.id,
                    "name": ws.name,
                    "root_path": ws.root_path,
                }),
            );
            guard.append_event(&event)?;
            ws
        };

        Ok(stored)
    }

    /// Lists structured adapter capability profiles enriched with live Herdr agent states.
    pub async fn list_agents(&self) -> Result<Vec<LiveAgentDto>> {
        let live_herdr_agents = match self.connect_herdr().await {
            Some(mut client) => client.list_agents().await.unwrap_or_default(),
            None => Vec::new(),
        };

        Ok(merge_agents(&live_herdr_agents))
    }

    /// Persists a new [`Run`] (redacting secrets first), appends an audit event, and
    /// safely dispatches the prompt to Herdr when reachable.
    pub async fn submit_prompt(&self, req: SubmitPromptRequest) -> Result<Run> {
        let workspace_path = req.workspace_path.trim();
        let agent_key = req.agent_key.trim();
        let prompt = req.prompt.trim();

        if workspace_path.is_empty() {
            return Err(DaemonError::Validation(
                "workspace_path must not be empty".to_string(),
            ));
        }
        if agent_key.is_empty() {
            return Err(DaemonError::Validation(
                "agent_key must not be empty".to_string(),
            ));
        }
        if prompt.is_empty() {
            return Err(DaemonError::Validation(
                "prompt must not be empty".to_string(),
            ));
        }

        let redacted_prompt = redact_secrets(prompt);

        let (workspace, stored_run) = {
            let mut guard = self.lock_storage()?;
            let ws = match guard.get_workspace_by_path(workspace_path)? {
                Some(existing) => existing,
                None => {
                    let candidate = Workspace::new(
                        derive_workspace_name(workspace_path),
                        workspace_path,
                        None,
                        None,
                    );
                    guard.upsert_workspace(&candidate)?
                }
            };

            let run = Run::new(&ws.id, None, agent_key, &redacted_prompt);
            let stored = guard.create_run(&run)?;

            let submitted_evt = Event::new(
                Some(ws.id.clone()),
                Some(stored.id.clone()),
                None,
                "run.submitted",
                &json!({
                    "agent_key": stored.agent_key,
                    "pane_id": req.pane_id,
                    "prompt": stored.prompt,
                }),
            );
            guard.append_event(&submitted_evt)?;
            (ws, stored)
        };

        // Attempt safe live dispatch to Herdr without ever auto-approving permissions.
        let dispatch_outcome = self
            .try_dispatch_prompt(agent_key, prompt, req.pane_id.as_deref())
            .await;

        let mut guard = self.lock_storage()?;
        match dispatch_outcome {
            DispatchOutcome::Dispatched { pane_id } => {
                let profile = resolve_adapter_profile(agent_key);
                let mut session = AgentSession::new(
                    &stored_run.id,
                    &profile.agent_key,
                    &pane_id,
                    profile.capabilities,
                );
                session.state = AgentState::Working;
                session.updated_at = Utc::now();
                guard.upsert_agent_session(&session)?;

                let evt = Event::new(
                    Some(workspace.id),
                    Some(stored_run.id.clone()),
                    Some(session.id),
                    "run.dispatched",
                    &json!({
                        "pane_id": pane_id,
                        "agent_key": agent_key,
                    }),
                );
                guard.append_event(&evt)?;
            }
            DispatchOutcome::Deferred { reason } => {
                let evt = Event::new(
                    Some(workspace.id),
                    Some(stored_run.id.clone()),
                    None,
                    "run.dispatch_deferred",
                    &json!({
                        "agent_key": agent_key,
                        "reason": reason,
                    }),
                );
                guard.append_event(&evt)?;
            }
        }

        Ok(stored_run)
    }

    /// Marks an existing run as `Cancelled`, appends an immutable `run.cancelled` event,
    /// and attempts a best-effort Ctrl-C interrupt on any bound Herdr pane.
    pub async fn cancel_run(&self, req: CancelRunRequest) -> Result<Run> {
        let run_id = req.run_id.trim();
        if run_id.is_empty() {
            return Err(DaemonError::Validation(
                "run_id must not be empty".to_string(),
            ));
        }

        let redacted_reason = req.reason.as_deref().map(redact_secrets);

        let (updated_run, pane_ids) = {
            let mut guard = self.lock_storage()?;
            let existing = guard
                .get_run(run_id)?
                .ok_or_else(|| DaemonError::NotFound(format!("run '{run_id}'")))?;

            let now = Utc::now();
            guard.update_run_status(
                run_id,
                RunStatus::Cancelled,
                Some(now),
                redacted_reason.as_deref(),
            )?;

            let sessions = guard.get_sessions_for_run(run_id)?;
            let pane_ids: Vec<String> = sessions.iter().map(|s| s.pane_id.clone()).collect();

            let evt = Event::new(
                Some(existing.workspace_id.clone()),
                Some(existing.id.clone()),
                sessions.first().map(|s| s.id.clone()),
                "run.cancelled",
                &json!({
                    "run_id": existing.id,
                    "reason": redacted_reason,
                }),
            );
            guard.append_event(&evt)?;

            let refreshed = guard
                .get_run(run_id)?
                .ok_or_else(|| DaemonError::NotFound(format!("run '{run_id}'")))?;
            (refreshed, pane_ids)
        };

        if !pane_ids.is_empty()
            && let Some(mut client) = self.connect_herdr().await
        {
            for pane_id in pane_ids {
                let _ = client.send_keys(pane_id, vec!["C-c".to_string()]).await;
            }
        }

        Ok(updated_run)
    }

    /// Reads recent terminal output from a Herdr pane and redacts secrets before returning.
    pub async fn read_terminal(&self, req: ReadTerminalRequest) -> Result<TerminalOutputDto> {
        let pane_id = req.pane_id.trim();
        if pane_id.is_empty() {
            return Err(DaemonError::Validation(
                "pane_id must not be empty".to_string(),
            ));
        }

        let mut client = self.connect_herdr().await.ok_or_else(|| {
            DaemonError::RuntimeUnavailable("Herdr terminal runtime is not reachable".to_string())
        })?;

        let read = client
            .read_pane_output(PaneReadParams::recent_text(pane_id, req.lines))
            .await?;

        let redacted_text = redact_secrets(&read.text);
        let redacted = redacted_text != read.text;

        Ok(TerminalOutputDto {
            pane_id: read.pane_id,
            text: redacted_text,
            redacted,
        })
    }

    fn lock_storage(&self) -> Result<std::sync::MutexGuard<'_, Storage>> {
        self.storage
            .lock()
            .map_err(|_| DaemonError::Internal("storage mutex poisoned".to_string()))
    }

    async fn connect_herdr(&self) -> Option<HerdrClient> {
        if !self.herdr_enabled {
            return None;
        }
        match &self.herdr_socket_path {
            Some(path) => HerdrClient::connect(path).await.ok(),
            None => HerdrClient::connect_default().await.ok(),
        }
    }

    async fn probe_herdr(&self) -> bool {
        let Some(mut client) = self.connect_herdr().await else {
            return false;
        };
        client.ping().await.is_ok()
    }

    async fn try_dispatch_prompt(
        &self,
        agent_key: &str,
        prompt: &str,
        pane_id: Option<&str>,
    ) -> DispatchOutcome {
        let Some(mut client) = self.connect_herdr().await else {
            return DispatchOutcome::Deferred {
                reason: "herdr runtime unreachable".to_string(),
            };
        };

        if let Some(target_pane) = pane_id.map(str::trim).filter(|s| !s.is_empty()) {
            match client
                .send_input(
                    target_pane,
                    Some(prompt.to_string()),
                    Some(vec!["Enter".to_string()]),
                )
                .await
            {
                Ok(()) => DispatchOutcome::Dispatched {
                    pane_id: target_pane.to_string(),
                },
                Err(err) => DispatchOutcome::Deferred {
                    reason: format!("pane dispatch failed: {err}"),
                },
            }
        } else {
            match client
                .prompt_agent(AgentPromptParams {
                    target: agent_key.to_string(),
                    text: prompt.to_string(),
                })
                .await
            {
                Ok(prompted) => DispatchOutcome::Dispatched {
                    pane_id: prompted.agent.pane_id,
                },
                Err(err) => DispatchOutcome::Deferred {
                    reason: format!("agent prompt dispatch failed: {err}"),
                },
            }
        }
    }
}

enum DispatchOutcome {
    Dispatched { pane_id: String },
    Deferred { reason: String },
}

fn derive_workspace_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn map_herdr_status(status: &AgentStatus) -> AgentState {
    match status {
        AgentStatus::Idle => AgentState::Idle,
        AgentStatus::Working => AgentState::Working,
        AgentStatus::Blocked => AgentState::Blocked,
        AgentStatus::Done => AgentState::Completed,
        AgentStatus::Unknown(raw) => AgentState::Unknown(if raw.is_empty() {
            "unknown".to_string()
        } else {
            raw.clone()
        }),
    }
}

fn merge_agents(live_agents: &[AgentInfo]) -> Vec<LiveAgentDto> {
    let mut results = Vec::new();
    let mut seen_keys = HashSet::new();

    for live in live_agents {
        let raw_key = live
            .agent
            .as_deref()
            .or(live.display_agent.as_deref())
            .or(live.name.as_deref())
            .unwrap_or("generic-cli");
        let profile = resolve_adapter_profile(raw_key);
        seen_keys.insert(profile.agent_key.clone());

        results.push(LiveAgentDto {
            agent_key: profile.agent_key,
            display_name: live
                .display_agent
                .clone()
                .or_else(|| live.name.clone())
                .unwrap_or(profile.display_name),
            pane_id: Some(live.pane_id.clone()),
            workspace_id: Some(live.workspace_id.clone()),
            state: map_herdr_status(&live.agent_status),
            capabilities: profile.capabilities,
            title: live.title.clone().or_else(|| live.terminal_title.clone()),
            cwd: live.foreground_cwd.clone().or_else(|| live.cwd.clone()),
            live: true,
        });
    }

    for profile in builtin_adapter_profiles() {
        if seen_keys.contains(&profile.agent_key) {
            continue;
        }
        results.push(LiveAgentDto {
            agent_key: profile.agent_key,
            display_name: profile.display_name,
            pane_id: None,
            workspace_id: None,
            state: AgentState::Unknown("offline".to_string()),
            capabilities: profile.capabilities,
            title: None,
            cwd: None,
            live: false,
        });
    }

    results
}

fn collect_blocked_agents(
    live_agents: &[AgentInfo],
    sessions: &[AgentSession],
) -> Vec<BlockedAgentDto> {
    let mut blocked = Vec::new();
    let mut seen_panes = HashSet::new();
    let now = Utc::now();

    for live in live_agents {
        if live.agent_status == AgentStatus::Blocked {
            let raw_key = live
                .agent
                .as_deref()
                .or(live.display_agent.as_deref())
                .unwrap_or("generic-cli");
            let profile = resolve_adapter_profile(raw_key);
            seen_panes.insert(live.pane_id.clone());

            blocked.push(BlockedAgentDto {
                agent_key: profile.agent_key,
                display_name: live
                    .display_agent
                    .clone()
                    .or_else(|| live.name.clone())
                    .unwrap_or(profile.display_name),
                pane_id: live.pane_id.clone(),
                workspace_id: Some(live.workspace_id.clone()),
                run_id: None,
                reason: live.state_labels.get("reason").cloned().or_else(|| {
                    Some("Agent is waiting for explicit human input or approval".to_string())
                }),
                observed_at: now,
            });
        }
    }

    for session in sessions {
        if session.state == AgentState::Blocked && !seen_panes.contains(&session.pane_id) {
            let profile = resolve_adapter_profile(&session.agent_key);
            seen_panes.insert(session.pane_id.clone());
            blocked.push(BlockedAgentDto {
                agent_key: profile.agent_key,
                display_name: profile.display_name,
                pane_id: session.pane_id.clone(),
                workspace_id: None,
                run_id: Some(session.run_id.clone()),
                reason: Some("Persisted session recorded in blocked state".to_string()),
                observed_at: session.updated_at,
            });
        }
    }

    blocked
}
