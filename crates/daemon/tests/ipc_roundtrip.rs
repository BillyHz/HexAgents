use std::path::PathBuf;
use std::sync::Arc;

use hexagents_daemon::{DaemonClient, DaemonConfig, DaemonServer, HexAgentsService};
use hexagents_domain::RunStatus;
use hexagents_protocol::{
    CancelRunRequest, OpenWorkspaceRequest, PROTOCOL_VERSION, ResponseEnvelope,
    SubmitPromptRequest, error_codes,
};
use uuid::Uuid;

fn unique_test_endpoint() -> PathBuf {
    let id = Uuid::new_v4();
    #[cfg(windows)]
    {
        PathBuf::from(format!(r"\\.\pipe\hexagents-daemon-test-{id}"))
    }
    #[cfg(not(windows))]
    {
        std::env::temp_dir().join(format!("hexagents-daemon-test-{id}.sock"))
    }
}

#[tokio::test]
async fn daemon_ipc_round_trip_and_reconnect_state_restoration() {
    let endpoint = unique_test_endpoint();
    let service = Arc::new(
        HexAgentsService::new(DaemonConfig::in_memory()).expect("create in-memory service"),
    );

    let server = DaemonServer::start(&endpoint, Arc::clone(&service))
        .await
        .expect("start daemon server");

    // First client session: handshake, open workspace, submit prompt with secret, cancel run.
    let mut client = DaemonClient::connect(&endpoint)
        .await
        .expect("connect first client");

    let handshake = client.handshake().await.expect("handshake");
    assert_eq!(handshake.protocol_version, PROTOCOL_VERSION);
    assert!(handshake.db_ready);
    assert!(!handshake.herdr_reachable);

    let ws = client
        .open_workspace(OpenWorkspaceRequest {
            path: "/repos/HexAgents".to_string(),
            name: Some("HexAgents".to_string()),
        })
        .await
        .expect("open workspace");
    assert_eq!(ws.name, "HexAgents");
    assert_eq!(ws.root_path, "/repos/HexAgents");

    let run = client
        .submit_prompt(SubmitPromptRequest {
            workspace_path: "/repos/HexAgents".to_string(),
            agent_key: "claude".to_string(),
            prompt: "Audit config with OPENAI_API_KEY=sk-proj-supersecret1234567890".to_string(),
            pane_id: None,
        })
        .await
        .expect("submit prompt");
    assert_eq!(run.workspace_id, ws.id);
    assert_eq!(run.status, RunStatus::Running);
    assert!(!run.prompt.contains("sk-proj-supersecret1234567890"));

    let cancelled = client
        .cancel_run(CancelRunRequest {
            run_id: run.id.clone(),
            reason: Some("Stopped by operator".to_string()),
        })
        .await
        .expect("cancel run");
    assert_eq!(cancelled.status, RunStatus::Cancelled);
    assert!(cancelled.finished_at.is_some());

    // Unsupported method must return a typed method_not_found error and never panic.
    let unknown_resp = client
        .call_envelope("does.not.exist", serde_json::json!({}))
        .await
        .expect("receive error envelope");
    match unknown_resp {
        ResponseEnvelope::Error { code, .. } => {
            assert_eq!(code, error_codes::METHOD_NOT_FOUND);
        }
        other => panic!("expected error envelope for unknown method, got {other:?}"),
    }

    // Drop the first client to simulate disconnect, then reconnect and restore full UI state.
    drop(client);

    let mut reconnected = DaemonClient::connect(&endpoint)
        .await
        .expect("reconnect second client");
    let snapshot = reconnected
        .snapshot()
        .await
        .expect("restore snapshot after reconnect");

    assert_eq!(snapshot.protocol_version, PROTOCOL_VERSION);
    assert!(snapshot.db_ready);
    assert_eq!(snapshot.workspaces.len(), 1);
    assert_eq!(snapshot.workspaces[0].id, ws.id);
    assert_eq!(snapshot.runs.len(), 1);
    assert_eq!(snapshot.runs[0].id, run.id);
    assert_eq!(snapshot.runs[0].status, RunStatus::Cancelled);
    assert!(
        snapshot
            .recent_events
            .iter()
            .any(|e| e.kind == "workspace.opened")
    );
    assert!(
        snapshot
            .recent_events
            .iter()
            .any(|e| e.kind == "run.submitted")
    );
    assert!(
        snapshot
            .recent_events
            .iter()
            .any(|e| e.kind == "run.cancelled")
    );
    assert!(!snapshot.agents.is_empty());

    drop(reconnected);
    server.shutdown().await;
}

#[tokio::test]
async fn daemon_ipc_validates_inputs_and_reports_typed_errors() {
    let endpoint = unique_test_endpoint();
    let service = Arc::new(
        HexAgentsService::new(DaemonConfig::in_memory()).expect("create in-memory service"),
    );
    let server = DaemonServer::start(&endpoint, service)
        .await
        .expect("start daemon server");

    let mut client = DaemonClient::connect(&endpoint)
        .await
        .expect("connect client");

    // Empty prompt -> validation_error
    let err = client
        .submit_prompt(SubmitPromptRequest {
            workspace_path: "/repos/HexAgents".to_string(),
            agent_key: "claude".to_string(),
            prompt: "   ".to_string(),
            pane_id: None,
        })
        .await
        .expect_err("empty prompt should fail");
    assert_eq!(err.protocol_code(), error_codes::INTERNAL_ERROR);
    match err {
        hexagents_daemon::DaemonError::Remote { code, .. } => {
            assert_eq!(code, error_codes::VALIDATION_ERROR);
        }
        other => panic!("expected Remote validation error, got {other:?}"),
    }

    // Missing run -> not_found
    let err = client
        .cancel_run(CancelRunRequest {
            run_id: "run-does-not-exist".to_string(),
            reason: None,
        })
        .await
        .expect_err("missing run should fail");
    match err {
        hexagents_daemon::DaemonError::Remote { code, .. } => {
            assert_eq!(code, error_codes::NOT_FOUND);
        }
        other => panic!("expected Remote not_found error, got {other:?}"),
    }

    // Read terminal while Herdr is disabled -> runtime_unavailable
    let err = client
        .read_terminal(hexagents_protocol::ReadTerminalRequest {
            pane_id: "pane-1".to_string(),
            lines: Some(50),
        })
        .await
        .expect_err("offline herdr should return runtime_unavailable");
    match err {
        hexagents_daemon::DaemonError::Remote { code, .. } => {
            assert_eq!(code, error_codes::RUNTIME_UNAVAILABLE);
        }
        other => panic!("expected Remote runtime_unavailable error, got {other:?}"),
    }

    // Structured agent list always reports builtin adapters honestly even offline
    let agents = client.list_agents().await.expect("list agents");
    assert!(agents.iter().any(|a| a.agent_key == "claude" && !a.live));

    drop(client);
    server.shutdown().await;
}
