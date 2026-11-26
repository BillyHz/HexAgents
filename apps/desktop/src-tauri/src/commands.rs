use std::sync::Arc;

use hexagents_daemon::{DaemonError, HexAgentsService};
use hexagents_domain::{Run, Workspace};
use hexagents_protocol::{
    CancelRunRequest, DaemonHandshake, LiveAgentDto, OpenWorkspaceRequest, ReadTerminalRequest,
    RuntimeSnapshot, SubmitPromptRequest, TerminalOutputDto,
};
use serde::Serialize;
use tauri::State;

/// Shared Tauri application state holding the authoritative [`HexAgentsService`].
#[derive(Clone)]
pub struct AppState {
    pub service: Arc<HexAgentsService>,
}

impl AppState {
    pub fn new(service: Arc<HexAgentsService>) -> Self {
        Self { service }
    }
}

/// Structured error serialized across the Tauri IPC bridge to the frontend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl From<DaemonError> for CommandError {
    fn from(err: DaemonError) -> Self {
        Self {
            code: err.protocol_code().to_string(),
            message: err.to_string(),
        }
    }
}

pub type CommandResult<T> = std::result::Result<T, CommandError>;

/// Returns daemon handshake metadata, protocol version, and storage/Herdr readiness.
#[tauri::command]
pub async fn daemon_handshake(state: State<'_, AppState>) -> CommandResult<DaemonHandshake> {
    state.service.handshake().await.map_err(Into::into)
}

/// Returns a complete durable + live runtime snapshot for UI hydration and reconnect recovery.
#[tauri::command]
pub async fn get_runtime_snapshot(state: State<'_, AppState>) -> CommandResult<RuntimeSnapshot> {
    state.service.snapshot().await.map_err(Into::into)
}

/// Registers or opens a workspace directory in durable SQLite storage.
#[tauri::command]
pub async fn open_workspace(
    state: State<'_, AppState>,
    request: OpenWorkspaceRequest,
) -> CommandResult<Workspace> {
    state
        .service
        .open_workspace(request)
        .await
        .map_err(Into::into)
}

/// Lists registered adapter capability profiles enriched with live Herdr agent states.
#[tauri::command]
pub async fn list_agents(state: State<'_, AppState>) -> CommandResult<Vec<LiveAgentDto>> {
    state.service.list_agents().await.map_err(Into::into)
}

/// Persists a new run (redacting secrets first) and safely dispatches the prompt via Herdr.
#[tauri::command]
pub async fn submit_prompt(
    state: State<'_, AppState>,
    request: SubmitPromptRequest,
) -> CommandResult<Run> {
    state
        .service
        .submit_prompt(request)
        .await
        .map_err(Into::into)
}

/// Cancels a run, records an immutable `run.cancelled` event, and interrupts bound Herdr panes.
#[tauri::command]
pub async fn cancel_run(
    state: State<'_, AppState>,
    request: CancelRunRequest,
) -> CommandResult<Run> {
    state.service.cancel_run(request).await.map_err(Into::into)
}

/// Reads recent terminal output from a Herdr pane after redacting secrets.
#[tauri::command]
pub async fn read_terminal_output(
    state: State<'_, AppState>,
    request: ReadTerminalRequest,
) -> CommandResult<TerminalOutputDto> {
    state
        .service
        .read_terminal(request)
        .await
        .map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexagents_daemon::DaemonConfig;
    use hexagents_domain::RunStatus;
    use hexagents_protocol::{PROTOCOL_VERSION, error_codes};

    fn test_service() -> Arc<HexAgentsService> {
        Arc::new(HexAgentsService::new(DaemonConfig::in_memory()).expect("in-memory service"))
    }

    #[tokio::test]
    async fn tauri_command_backing_service_delegates_without_duplicating_logic() {
        let svc = test_service();

        let handshake = svc.handshake().await.expect("handshake");
        assert_eq!(handshake.protocol_version, PROTOCOL_VERSION);
        assert!(handshake.db_ready);

        let ws = svc
            .open_workspace(OpenWorkspaceRequest {
                path: "/repos/HexAgents".to_string(),
                name: Some("HexAgents".to_string()),
            })
            .await
            .expect("open workspace");
        assert_eq!(ws.name, "HexAgents");

        let run = svc
            .submit_prompt(SubmitPromptRequest {
                workspace_path: "/repos/HexAgents".to_string(),
                agent_key: "claude".to_string(),
                prompt: "Check token ghp_0123456789abcdef0123456789abcdef0123".to_string(),
                pane_id: None,
            })
            .await
            .expect("submit prompt");
        assert!(!run.prompt.contains("ghp_0123456789abcdef"));

        let cancelled = svc
            .cancel_run(CancelRunRequest {
                run_id: run.id.clone(),
                reason: Some("User cancelled".to_string()),
            })
            .await
            .expect("cancel run");
        assert_eq!(cancelled.status, RunStatus::Cancelled);

        let snapshot = svc.snapshot().await.expect("snapshot");
        assert_eq!(snapshot.workspaces.len(), 1);
        assert_eq!(snapshot.runs.len(), 1);
        assert_eq!(snapshot.runs[0].status, RunStatus::Cancelled);
    }

    #[tokio::test]
    async fn command_error_preserves_machine_readable_protocol_codes() {
        let svc = test_service();
        let err: CommandError = svc
            .read_terminal(ReadTerminalRequest {
                pane_id: "pane-1".to_string(),
                lines: Some(50),
            })
            .await
            .expect_err("offline herdr should fail")
            .into();
        assert_eq!(err.code, error_codes::RUNTIME_UNAVAILABLE);
    }
}
