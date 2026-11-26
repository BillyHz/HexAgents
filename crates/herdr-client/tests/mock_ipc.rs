use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use herdr_client::{
    AgentStatus, HerdrClient, HerdrError, HerdrEvent, MIN_SUPPORTED_PROTOCOL_VERSION,
    PaneReadParams, ReadFormat, ReadSource, Subscription,
};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

static TEST_COUNTER: AtomicU64 = AtomicU64::new(1);

fn unique_endpoint_path(tag: &str) -> PathBuf {
    let seq = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();

    #[cfg(windows)]
    {
        PathBuf::from(format!(r"\\.\pipe\hexagents-mock-{tag}-{pid}-{seq}"))
    }

    #[cfg(unix)]
    {
        std::env::temp_dir().join(format!("hexagents-mock-{tag}-{pid}-{seq}.sock"))
    }
}

/// Spawns a single-connection mock IPC server that handles newline-delimited requests
/// by invoking `handler(request_line) -> Vec<String>` (zero, one, or multiple response lines).
/// If `handler` returns an empty Vec, the server immediately closes the connection (EOF).
#[cfg(windows)]
async fn spawn_mock_server<F>(endpoint: PathBuf, mut handler: F) -> tokio::task::JoinHandle<()>
where
    F: FnMut(String) -> Vec<String> + Send + 'static,
{
    use tokio::net::windows::named_pipe::ServerOptions;

    let pipe_name = endpoint.to_string_lossy().into_owned();
    let server = ServerOptions::new()
        .first_pipe_instance(true)
        .create(&pipe_name)
        .expect("create Windows named pipe server");

    tokio::spawn(async move {
        server.connect().await.expect("accept client connection");
        let (read_half, mut write_half) = tokio::io::split(server);
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();

        loop {
            line.clear();
            let bytes = reader.read_line(&mut line).await.expect("read line");
            if bytes == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]).to_string();
            let replies = handler(trimmed);
            if replies.is_empty() {
                break;
            }
            for reply in replies {
                write_half
                    .write_all(reply.as_bytes())
                    .await
                    .expect("write reply");
                write_half.write_all(b"\n").await.expect("write newline");
            }
            write_half.flush().await.expect("flush reply");
        }
    })
}

#[cfg(unix)]
async fn spawn_mock_server<F>(endpoint: PathBuf, mut handler: F) -> tokio::task::JoinHandle<()>
where
    F: FnMut(String) -> Vec<String> + Send + 'static,
{
    let _ = std::fs::remove_file(&endpoint);
    let listener = tokio::net::UnixListener::bind(&endpoint).expect("bind Unix socket server");
    let cleanup_path = endpoint.clone();

    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("accept client connection");
        let (read_half, mut write_half) = stream.into_split();
        let mut reader = BufReader::new(read_half);
        let mut line = String::new();

        loop {
            line.clear();
            let bytes = reader.read_line(&mut line).await.expect("read line");
            if bytes == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(&['\r', '\n'][..]).to_string();
            let replies = handler(trimmed);
            if replies.is_empty() {
                break;
            }
            for reply in replies {
                write_half
                    .write_all(reply.as_bytes())
                    .await
                    .expect("write reply");
                write_half.write_all(b"\n").await.expect("write newline");
            }
            write_half.flush().await.expect("flush reply");
        }
        let _ = std::fs::remove_file(cleanup_path);
    })
}

#[tokio::test]
async fn roundtrip_ping_negotiate_snapshot_and_lists() {
    let endpoint = unique_endpoint_path("roundtrip");
    let server_task = spawn_mock_server(endpoint.clone(), |raw| {
        let req: Value = serde_json::from_str(&raw).expect("valid request JSON");
        let id = req["id"].as_str().unwrap();
        let method = req["method"].as_str().unwrap();

        let result = match method {
            "ping" => json!({
                "type": "pong",
                "version": "0.9.3",
                "protocol": 22,
                "capabilities": {
                    "live_handoff": true,
                    "detached_server_daemon": true,
                    "endpoint_protocol_generation": 1,
                    "health_check": true,
                    "future_cap": true
                },
                "extra_ignored": 42
            }),
            "session.snapshot" => json!({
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
                        "agent_status": "working"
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
                        "agent_status": "working",
                        "revision": 5,
                        "agent": "claude"
                    }],
                    "agents": [{
                        "terminal_id": "term-1",
                        "pane_id": "pane-1",
                        "workspace_id": "ws-1",
                        "tab_id": "tab-1",
                        "focused": true,
                        "agent_status": "working",
                        "revision": 5,
                        "agent": "claude",
                        "interactive_ready": true
                    }],
                    "layouts": [],
                    "focused_workspace_id": "ws-1",
                    "focused_tab_id": "tab-1",
                    "focused_pane_id": "pane-1"
                }
            }),
            "workspace.list" => json!({
                "type": "workspace_list",
                "workspaces": []
            }),
            "pane.list" => {
                assert_eq!(req["params"]["workspace_id"], "ws-1");
                json!({
                    "type": "pane_list",
                    "panes": []
                })
            }
            "agent.list" => json!({
                "type": "agent_list",
                "agents": []
            }),
            other => panic!("unexpected method: {other}"),
        };

        vec![json!({ "id": id, "result": result }).to_string()]
    })
    .await;

    let mut client = HerdrClient::connect(&endpoint)
        .await
        .expect("connect to mock server");
    assert_eq!(client.socket_path(), endpoint.as_path());

    let pong = client.negotiate().await.expect("negotiate succeeds");
    assert_eq!(pong.version, "0.9.3");
    assert_eq!(pong.protocol, 22);
    assert!(pong.capabilities.live_handoff);

    let snap = client.snapshot().await.expect("snapshot succeeds");
    assert_eq!(snap.workspaces.len(), 1);
    assert_eq!(snap.panes.len(), 1);
    assert_eq!(snap.agents.len(), 1);
    assert_eq!(snap.agents[0].agent_status, AgentStatus::Working);

    assert!(client.list_workspaces().await.unwrap().is_empty());
    assert!(
        client
            .list_panes(Some("ws-1".to_string()))
            .await
            .unwrap()
            .is_empty()
    );
    assert!(client.list_agents().await.unwrap().is_empty());

    drop(client);
    server_task.await.unwrap();
}

#[tokio::test]
async fn negotiate_rejects_unsupported_protocol_version() {
    let endpoint = unique_endpoint_path("proto-mismatch");
    let server_task = spawn_mock_server(endpoint.clone(), |raw| {
        let req: Value = serde_json::from_str(&raw).unwrap();
        let id = req["id"].as_str().unwrap();
        vec![
            json!({
                "id": id,
                "result": {
                    "type": "pong",
                    "version": "0.8.0",
                    "protocol": 21,
                    "capabilities": { "live_handoff": false }
                }
            })
            .to_string(),
        ]
    })
    .await;

    let mut client = HerdrClient::connect(&endpoint).await.unwrap();
    let err = client.negotiate().await.unwrap_err();
    assert!(matches!(
        err,
        HerdrError::UnsupportedProtocol {
            server_protocol: 21,
            min_supported
        } if min_supported == MIN_SUPPORTED_PROTOCOL_VERSION
    ));

    drop(client);
    server_task.await.unwrap();
}

#[tokio::test]
async fn protocol_errors_id_mismatch_unexpected_type_and_malformed_lines() {
    let endpoint = unique_endpoint_path("errors");
    let mut step = 0u32;
    let server_task = spawn_mock_server(endpoint.clone(), move |raw| {
        let req: Value = serde_json::from_str(&raw).unwrap();
        let id = req["id"].as_str().unwrap().to_string();
        step += 1;
        match step {
            1 => vec![
                json!({
                    "id": id,
                    "error": { "code": "pane_not_found", "message": "Pane does not exist" }
                })
                .to_string(),
            ],
            2 => vec![
                json!({
                    "id": "wrong-id",
                    "result": { "type": "pong", "version": "0.9.3", "protocol": 22 }
                })
                .to_string(),
            ],
            3 => vec![
                json!({
                    "id": id,
                    "result": { "type": "unexpected_variant" }
                })
                .to_string(),
            ],
            4 => vec!["{not valid json".to_string()],
            5 => vec![String::new()],
            _ => vec![], // close stream (EOF)
        }
    })
    .await;

    let mut client = HerdrClient::connect(&endpoint).await.unwrap();

    // 1. Protocol error envelope
    assert!(matches!(
        client.ping().await.unwrap_err(),
        HerdrError::ProtocolError { code, .. } if code == "pane_not_found"
    ));

    // 2. Request ID mismatch
    assert!(matches!(
        client.ping().await.unwrap_err(),
        HerdrError::RequestIdMismatch { actual, .. } if actual == "wrong-id"
    ));

    // 3. Unexpected result type
    assert!(matches!(
        client.ping().await.unwrap_err(),
        HerdrError::UnexpectedResponse {
            expected: "pong",
            actual
        } if actual == "unexpected_variant"
    ));

    // 4. Malformed JSON line
    assert!(matches!(
        client.ping().await.unwrap_err(),
        HerdrError::Serialization(_)
    ));

    // 5. Empty line
    assert!(matches!(
        client.ping().await.unwrap_err(),
        HerdrError::Serialization(_)
    ));

    // 6. Clean EOF -> StreamClosed
    assert!(matches!(
        client.ping().await.unwrap_err(),
        HerdrError::StreamClosed
    ));

    drop(client);
    server_task.await.unwrap();
}

#[tokio::test]
async fn roundtrip_send_input_and_read_pane_output() {
    let endpoint = unique_endpoint_path("io");
    let server_task = spawn_mock_server(endpoint.clone(), |raw| {
        let req: Value = serde_json::from_str(&raw).unwrap();
        let id = req["id"].as_str().unwrap();
        let method = req["method"].as_str().unwrap();

        let result = match method {
            "pane.send_text" => {
                assert_eq!(req["params"]["pane_id"], "p-1");
                assert_eq!(req["params"]["text"], "echo hi");
                json!({ "type": "ok" })
            }
            "pane.send_keys" => {
                assert_eq!(req["params"]["keys"], json!(["Enter"]));
                json!({ "type": "ok" })
            }
            "pane.send_input" => {
                assert_eq!(req["params"]["pane_id"], "p-1");
                assert_eq!(req["params"]["text"], "ls");
                assert_eq!(req["params"]["keys"], json!(["Enter"]));
                json!({ "type": "ok" })
            }
            "pane.read" => {
                assert_eq!(req["params"]["pane_id"], "p-1");
                assert_eq!(req["params"]["source"], "recent");
                assert_eq!(req["params"]["format"], "text");
                assert_eq!(req["params"]["lines"], 20);
                json!({
                    "type": "pane_read",
                    "read": {
                        "pane_id": "p-1",
                        "workspace_id": "ws-1",
                        "tab_id": "tab-1",
                        "source": "recent",
                        "format": "text",
                        "text": "hello world\n",
                        "revision": 11,
                        "truncated": false
                    }
                })
            }
            other => panic!("unexpected method: {other}"),
        };

        vec![json!({ "id": id, "result": result }).to_string()]
    })
    .await;

    let mut client = HerdrClient::connect(&endpoint).await.unwrap();

    // Validation guard: empty send_input fails locally without sending over wire.
    assert!(matches!(
        client.send_input("p-1", None, None).await.unwrap_err(),
        HerdrError::InvalidInput(_)
    ));
    assert!(matches!(
        client
            .send_input("p-1", None, Some(vec![]))
            .await
            .unwrap_err(),
        HerdrError::InvalidInput(_)
    ));

    client.send_text("p-1", "echo hi").await.unwrap();
    client
        .send_keys("p-1", vec!["Enter".to_string()])
        .await
        .unwrap();
    client
        .send_input(
            "p-1",
            Some("ls".to_string()),
            Some(vec!["Enter".to_string()]),
        )
        .await
        .unwrap();

    let output = client
        .read_pane_output(PaneReadParams::recent_text("p-1", Some(20)))
        .await
        .unwrap();
    assert_eq!(output.pane_id, "p-1");
    assert_eq!(output.source, ReadSource::Recent);
    assert_eq!(output.format, ReadFormat::Text);
    assert_eq!(output.text, "hello world\n");
    assert_eq!(output.revision, 11);
    assert!(!output.truncated);

    drop(client);
    server_task.await.unwrap();
}

#[tokio::test]
async fn subscribe_rejects_empty_and_streams_mixed_events_until_eof() {
    let endpoint = unique_endpoint_path("subscribe");
    let server_task = spawn_mock_server(endpoint.clone(), |raw| {
        let req: Value = serde_json::from_str(&raw).unwrap();
        let id = req["id"].as_str().unwrap();
        assert_eq!(req["method"], "events.subscribe");

        vec![
            json!({ "id": id, "result": { "type": "subscription_started" } }).to_string(),
            json!({
                "event": "pane_agent_detected",
                "data": {
                    "type": "pane_agent_detected",
                    "pane_id": "p-1",
                    "workspace_id": "ws-1",
                    "agent": "claude",
                    "released": false
                }
            })
            .to_string(),
            json!({
                "event": "pane.agent_status_changed",
                "data": {
                    "pane_id": "p-1",
                    "workspace_id": "ws-1",
                    "agent_status": "blocked",
                    "agent": "claude"
                }
            })
            .to_string(),
            json!({
                "event": "pane.output_matched",
                "data": {
                    "pane_id": "p-1",
                    "matched_line": "ready>",
                    "read": {
                        "pane_id": "p-1",
                        "workspace_id": "ws-1",
                        "tab_id": "tab-1",
                        "source": "recent",
                        "format": "text",
                        "text": "ready>\n",
                        "revision": 4,
                        "truncated": false
                    }
                }
            })
            .to_string(),
            json!({
                "event": "future.unknown_event",
                "data": { "foo": 123 }
            })
            .to_string(),
        ]
    })
    .await;

    // Empty subscription guard (separate client not needed for server yet, test on fresh client)
    let client_empty = HerdrClient::connect(&endpoint).await.unwrap();
    let err = match client_empty.subscribe(vec![]).await {
        Ok(_) => panic!("empty subscriptions must fail"),
        Err(err) => err,
    };
    assert!(matches!(err, HerdrError::InvalidInput(_)));
    server_task.await.unwrap();

    // Now test full streaming on a fresh mock server instance.
    let endpoint2 = unique_endpoint_path("subscribe-stream");
    let server_task2 = spawn_mock_server(endpoint2.clone(), |raw| {
        let req: Value = serde_json::from_str(&raw).unwrap();
        let id = req["id"].as_str().unwrap();
        assert_eq!(req["method"], "events.subscribe");

        vec![
            json!({ "id": id, "result": { "type": "subscription_started" } }).to_string(),
            json!({
                "event": "pane_agent_detected",
                "data": {
                    "type": "pane_agent_detected",
                    "pane_id": "p-1",
                    "workspace_id": "ws-1",
                    "agent": "claude",
                    "released": false
                }
            })
            .to_string(),
            json!({
                "event": "pane.agent_status_changed",
                "data": {
                    "pane_id": "p-1",
                    "workspace_id": "ws-1",
                    "agent_status": "blocked",
                    "agent": "claude"
                }
            })
            .to_string(),
            json!({
                "event": "pane.output_matched",
                "data": {
                    "pane_id": "p-1",
                    "matched_line": "ready>",
                    "read": {
                        "pane_id": "p-1",
                        "workspace_id": "ws-1",
                        "tab_id": "tab-1",
                        "source": "recent",
                        "format": "text",
                        "text": "ready>\n",
                        "revision": 4,
                        "truncated": false
                    }
                }
            })
            .to_string(),
            json!({
                "event": "future.unknown_event",
                "data": { "foo": 123 }
            })
            .to_string(),
        ]
    })
    .await;

    let client = HerdrClient::connect(&endpoint2).await.unwrap();
    let mut stream = client
        .subscribe(vec![
            Subscription::PaneAgentDetected,
            Subscription::PaneAgentStatusChanged {
                pane_id: "p-1".to_string(),
            },
        ])
        .await
        .expect("subscribe succeeds");

    let ev1 = stream.next_event().await.unwrap().expect("event 1");
    assert!(matches!(ev1, HerdrEvent::PaneAgentDetected(_)));

    let ev2 = stream.next_event().await.unwrap().expect("event 2");
    assert!(matches!(
        ev2,
        HerdrEvent::PaneAgentStatusChanged(e) if e.agent_status == AgentStatus::Blocked
    ));

    let ev3 = stream.next_event().await.unwrap().expect("event 3");
    assert!(matches!(
        ev3,
        HerdrEvent::PaneOutputMatched(e) if e.matched_line == "ready>" && e.read.revision == 4
    ));

    let ev4 = stream.next_event().await.unwrap().expect("event 4");
    assert!(matches!(
        ev4,
        HerdrEvent::Unknown { event, .. } if event == "future.unknown_event"
    ));

    // Drop stream so server loop finishes cleanly.
    drop(stream);
    server_task2.await.unwrap();
}
