use std::path::{Path, PathBuf};

use herdr_client::protocol::{
    AgentInfo, AgentStatus, EventsSubscribeParams, HerdrEvent, PaneAgentDetectedEvent,
    PaneAgentStatusChangedEvent, PaneOutputChangedEvent, PaneOutputMatchedEvent, PaneReadParams,
    PaneReadResult, PongResult, ReadFormat, ReadSource, SessionSnapshot, Subscription,
    WireEventEnvelope, WireResponse,
};
use herdr_client::transport::to_windows_pipe_name;
use herdr_client::{HerdrClient, HerdrError, parse_status_output};

#[test]
fn wire_response_error_envelope_with_extra_fields_and_empty_message() {
    let json = r#"{
        "id": "hex-42",
        "error": {
            "code": "internal_error",
            "message": "",
            "details": { "retryable": true }
        },
        "extra_top_level": 999
    }"#;

    let resp: WireResponse = serde_json::from_str(json).expect("valid error envelope");
    let WireResponse::Error(err) = resp else {
        panic!("expected ErrorResponse variant");
    };
    assert_eq!(err.id, "hex-42");
    assert_eq!(err.error.code, "internal_error");
    assert_eq!(err.error.message, "");
}

#[test]
fn wire_response_rejects_malformed_empty_and_whitespace_json() {
    for invalid in ["", "   ", "\t\n", "{", r#"{"id": "hex-1"}"#, "null", "[]"] {
        assert!(
            serde_json::from_str::<WireResponse>(invalid).is_err(),
            "expected deserialization error for input: {invalid:?}"
        );
    }
}

#[test]
fn agent_status_boundary_values_never_guess_or_panic() {
    let cases = [
        (r#""""#, AgentStatus::Unknown(String::new()), "unknown"),
        (
            r#""unknown""#,
            AgentStatus::Unknown("unknown".to_string()),
            "unknown",
        ),
        (
            r#""  working  ""#,
            AgentStatus::Unknown("  working  ".to_string()),
            "  working  ",
        ),
        (
            r#""WORKING""#,
            AgentStatus::Unknown("WORKING".to_string()),
            "WORKING",
        ),
        (
            r#""awaiting_approval_🚀""#,
            AgentStatus::Unknown("awaiting_approval_🚀".to_string()),
            "awaiting_approval_🚀",
        ),
    ];

    for (raw_json, expected_variant, expected_str) in cases {
        let parsed: AgentStatus =
            serde_json::from_str(raw_json).expect("any JSON string must deserialize");
        assert_eq!(parsed, expected_variant);
        assert_eq!(parsed.as_str(), expected_str);
        assert_eq!(parsed.to_string(), expected_str);
    }
}

#[test]
fn pong_and_snapshot_ignore_oversized_and_unknown_fields() {
    let huge_blob = "x".repeat(64 * 1024);
    let pong_json = serde_json::json!({
        "type": "pong",
        "version": "0.9.99",
        "protocol": 22,
        "capabilities": {
            "live_handoff": true,
            "detached_server_daemon": false,
            "unknown_cap_flag": true,
            "nested_unknown": { "a": [1, 2, 3] }
        },
        "oversized_unknown": huge_blob
    });

    let pong: PongResult = serde_json::from_value(pong_json).expect("pong ignores unknown fields");
    assert_eq!(pong.version, "0.9.99");
    assert_eq!(pong.protocol, 22);
    assert!(pong.capabilities.live_handoff);
    assert!(!pong.capabilities.detached_server_daemon);

    let snapshot_json = serde_json::json!({
        "version": "0.9.3",
        "protocol": 22,
        "workspaces": [],
        "tabs": [],
        "panes": [],
        "agents": [{
            "terminal_id": "t-1",
            "pane_id": "p-1",
            "workspace_id": "w-1",
            "tab_id": "tab-1",
            "focused": false,
            "agent_status": "mystery_state",
            "revision": 0,
            "unmodeled_agent_field": huge_blob
        }],
        "layouts": [{"future_layout": true}],
        "future_snapshot_field": "ignored"
    });

    let snapshot: SessionSnapshot =
        serde_json::from_value(snapshot_json).expect("snapshot ignores unknown fields");
    assert_eq!(snapshot.agents.len(), 1);
    let agent: &AgentInfo = &snapshot.agents[0];
    assert_eq!(
        agent.agent_status,
        AgentStatus::Unknown("mystery_state".to_string())
    );
}

#[test]
fn wire_event_envelope_normalizes_snake_case_dot_separated_and_malformed_events() {
    // 1. snake_case pane_agent_status_changed
    let snake = WireEventEnvelope {
        event: "pane_agent_status_changed".to_string(),
        data: serde_json::json!({
            "type": "pane_agent_status_changed",
            "pane_id": "p-1",
            "workspace_id": "w-1",
            "agent_status": "blocked",
            "extra": true
        }),
    };
    assert!(matches!(
        snake.into_typed(),
        HerdrEvent::PaneAgentStatusChanged(PaneAgentStatusChangedEvent {
            pane_id,
            workspace_id,
            agent_status: AgentStatus::Blocked,
            ..
        }) if pane_id == "p-1" && workspace_id == "w-1"
    ));

    // 2. dot-separated pane.agent_status_changed
    let dotted = WireEventEnvelope {
        event: "pane.agent_status_changed".to_string(),
        data: serde_json::json!({
            "pane_id": "p-2",
            "workspace_id": "w-1",
            "agent_status": "done",
            "agent": "claude"
        }),
    };
    assert!(matches!(
        dotted.into_typed(),
        HerdrEvent::PaneAgentStatusChanged(PaneAgentStatusChangedEvent {
            pane_id,
            agent_status: AgentStatus::Done,
            ..
        }) if pane_id == "p-2"
    ));

    // 3. dot-separated pane.output_matched matching Herdr v22 schema exactly
    let matched = WireEventEnvelope {
        event: "pane.output_matched".to_string(),
        data: serde_json::json!({
            "pane_id": "p-3",
            "matched_line": "Build succeeded",
            "read": {
                "pane_id": "p-3",
                "workspace_id": "w-1",
                "tab_id": "tab-1",
                "source": "recent",
                "format": "text",
                "text": "Build succeeded\n",
                "revision": 12,
                "truncated": false
            }
        }),
    };
    match matched.into_typed() {
        HerdrEvent::PaneOutputMatched(ev) => {
            let ev: PaneOutputMatchedEvent = *ev;
            assert_eq!(ev.pane_id, "p-3");
            assert_eq!(ev.matched_line, "Build succeeded");
            assert_eq!(ev.read.workspace_id, "w-1");
            assert_eq!(ev.read.revision, 12);
        }
        other => panic!("expected PaneOutputMatched, got {other:?}"),
    }

    // 4. snake_case pane_output_changed & pane_agent_detected
    let output_changed = WireEventEnvelope {
        event: "pane_output_changed".to_string(),
        data: serde_json::json!({
            "type": "pane_output_changed",
            "pane_id": "p-4",
            "workspace_id": "w-1",
            "revision": 99
        }),
    };
    assert!(matches!(
        output_changed.into_typed(),
        HerdrEvent::PaneOutputChanged(PaneOutputChangedEvent {
            pane_id,
            revision: 99,
            ..
        }) if pane_id == "p-4"
    ));

    let agent_detected = WireEventEnvelope {
        event: "pane_agent_detected".to_string(),
        data: serde_json::json!({
            "type": "pane_agent_detected",
            "pane_id": "p-5",
            "workspace_id": "w-1",
            "agent": "codex",
            "released": false
        }),
    };
    assert!(matches!(
        agent_detected.into_typed(),
        HerdrEvent::PaneAgentDetected(PaneAgentDetectedEvent {
            pane_id,
            released: false,
            ..
        }) if pane_id == "p-5"
    ));

    // 5. Malformed payload for a known event degrades to Unknown without panicking
    let malformed = WireEventEnvelope {
        event: "pane_agent_status_changed".to_string(),
        data: serde_json::json!({ "pane_id": "p-1" }), // missing workspace_id and agent_status
    };
    assert!(matches!(
        malformed.into_typed(),
        HerdrEvent::Unknown { event, .. } if event == "pane_agent_status_changed"
    ));
}

#[test]
fn subscriptions_and_read_params_conform_to_schema_fixture() {
    let fixture_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("herdr")
        .join("schema-v0.9.3-p22.json");
    let raw = std::fs::read_to_string(&fixture_path).expect("fixture must exist");
    let doc: serde_json::Value = serde_json::from_str(&raw).expect("valid JSON fixture");

    let schema_sub_types: Vec<&str> = doc["schemas"]["request"]["$defs"]["Subscription"]["oneOf"]
        .as_array()
        .expect("Subscription.oneOf array")
        .iter()
        .filter_map(|v| v["properties"]["type"]["const"].as_str())
        .collect();

    let mut all_subs = Subscription::default_global_events();
    all_subs.push(Subscription::PaneAgentStatusChanged {
        pane_id: "p-1".to_string(),
    });
    all_subs.push(Subscription::PaneScrollChanged {
        pane_id: "p-1".to_string(),
    });
    all_subs.push(Subscription::PaneOutputMatched {
        pane_id: "p-1".to_string(),
        source: ReadSource::Recent,
        pattern: "DONE".to_string(),
    });
    all_subs.push(Subscription::LayoutUpdated);

    let serialized = serde_json::to_value(EventsSubscribeParams {
        subscriptions: all_subs,
    })
    .expect("serialize subscriptions");
    for entry in serialized["subscriptions"].as_array().unwrap() {
        let ty = entry["type"].as_str().expect("subscription type string");
        assert!(
            schema_sub_types.contains(&ty),
            "subscription type '{ty}' not present in protocol v22 schema"
        );
    }

    let read_params = serde_json::to_value(PaneReadParams::recent_text("p-1", Some(50)))
        .expect("serialize PaneReadParams");
    assert_eq!(read_params["pane_id"], "p-1");
    assert_eq!(read_params["source"], "recent");
    assert_eq!(read_params["format"], "text");
    assert_eq!(read_params["lines"], 50);
    assert_eq!(read_params["strip_ansi"], true);

    let read_result: PaneReadResult = serde_json::from_value(serde_json::json!({
        "pane_id": "p-1",
        "workspace_id": "w-1",
        "tab_id": "tab-1",
        "source": "recent_unwrapped",
        "format": "ansi",
        "text": "\u{1b}[32mok\u{1b}[0m",
        "revision": 3,
        "truncated": true
    }))
    .expect("deserialize PaneReadResult");
    assert_eq!(read_result.source, ReadSource::RecentUnwrapped);
    assert_eq!(read_result.format, ReadFormat::Ansi);
    assert!(read_result.truncated);
}

#[test]
fn windows_named_pipe_path_conversion_edge_cases() {
    assert_eq!(to_windows_pipe_name(Path::new("")), r"\\.\pipe\");
    assert_eq!(
        to_windows_pipe_name(Path::new("herdr.sock")),
        r"\\.\pipe\herdr.sock"
    );
    assert_eq!(
        to_windows_pipe_name(Path::new(r"\\.\pipe\already-prefixed")),
        r"\\.\pipe\already-prefixed"
    );
    assert_eq!(
        to_windows_pipe_name(Path::new(r"\\?\pipe\device-namespace")),
        r"\\?\pipe\device-namespace"
    );
    assert_eq!(
        to_windows_pipe_name(Path::new(r"\\.\PIPE\UpperCase")),
        r"\\.\PIPE\UpperCase"
    );
}

#[test]
fn parse_status_output_edge_cases() {
    let empty = parse_status_output("");
    assert_eq!(empty.client_version, None);
    assert_eq!(empty.socket_path, None);

    let malformed = parse_status_output("client:\n  protocol: not_a_number\n  version:\nrandom\n");
    assert_eq!(malformed.client_protocol, None);
    assert_eq!(malformed.client_version, None);

    let with_colons =
        parse_status_output("server:\n  socket: C:\\Program Files\\herdr\\herdr.sock  \n");
    assert_eq!(
        with_colons.socket_path,
        Some(PathBuf::from(r"C:\Program Files\herdr\herdr.sock"))
    );
}

#[tokio::test]
async fn connect_missing_socket_returns_typed_connection_failed_error() {
    let missing = PathBuf::from(format!(
        "hexagents-nonexistent-socket-{}-test.sock",
        std::process::id()
    ));
    let err = match HerdrClient::connect(&missing).await {
        Ok(_) => panic!("connecting to a non-existent socket must fail"),
        Err(err) => err,
    };

    match err {
        HerdrError::ConnectionFailed { path, .. } => {
            assert_eq!(path, missing);
        }
        other => panic!("expected HerdrError::ConnectionFailed, got {other:?}"),
    }
}
