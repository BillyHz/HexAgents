use std::path::PathBuf;

use herdr_client::protocol::{
    AgentStatus, HerdrEvent, PongResult, SessionSnapshot, WireEventEnvelope, WireResponse,
};

fn protocol_fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
        .join("protocol")
}

#[test]
fn ping_pong_v22_fixture_deserializes_cleanly() {
    let path = protocol_fixtures_dir().join("ping-pong-v22.json");
    let raw = std::fs::read_to_string(&path).expect("read ping-pong-v22.json");
    let doc: serde_json::Value = serde_json::from_str(&raw).expect("parse ping-pong fixture JSON");

    assert_eq!(doc["request"]["method"], "ping");

    let response: WireResponse =
        serde_json::from_value(doc["response"].clone()).expect("deserialize WireResponse");
    let WireResponse::Success(ok) = response else {
        panic!("expected WireResponse::Success for ping-pong fixture");
    };
    assert_eq!(ok.id, "hex-1");

    let pong: PongResult = serde_json::from_value(ok.result).expect("deserialize PongResult");
    assert_eq!(pong.version, "0.9.3");
    assert_eq!(pong.protocol, 22);
    assert!(!pong.capabilities.live_handoff);
    assert!(!pong.capabilities.detached_server_daemon);
    assert_eq!(pong.capabilities.endpoint_protocol_generation, Some(1));
    assert!(pong.capabilities.health_check);
    assert!(!pong.capabilities.ssh_agent_registration);
    assert!(pong.capabilities.surface_interest);
}

#[test]
fn snapshot_v22_fixture_deserializes_cleanly() {
    let path = protocol_fixtures_dir().join("snapshot-v22.json");
    let raw = std::fs::read_to_string(&path).expect("read snapshot-v22.json");

    let response: WireResponse =
        serde_json::from_str(&raw).expect("deserialize snapshot WireResponse");
    let WireResponse::Success(ok) = response else {
        panic!("expected WireResponse::Success for snapshot fixture");
    };
    assert_eq!(ok.id, "hex-2");
    assert_eq!(ok.result["type"], "session_snapshot");

    let snapshot: SessionSnapshot =
        serde_json::from_value(ok.result["snapshot"].clone()).expect("deserialize SessionSnapshot");
    assert_eq!(snapshot.version, "0.9.3");
    assert_eq!(snapshot.protocol, 22);
    assert_eq!(snapshot.workspaces.len(), 1);
    assert_eq!(snapshot.tabs.len(), 1);
    assert_eq!(snapshot.panes.len(), 2);
    assert_eq!(snapshot.agents.len(), 2);
    assert_eq!(snapshot.focused_workspace_id.as_deref(), Some("ws-01"));
    assert_eq!(snapshot.focused_pane_id.as_deref(), Some("pane-01"));

    assert_eq!(snapshot.panes[0].pane_id, "pane-01");
    assert_eq!(snapshot.panes[0].agent_status, AgentStatus::Working);
    assert_eq!(
        snapshot.panes[0]
            .agent_session
            .as_ref()
            .map(|s| s.value.as_str()),
        Some("claude-sess-001")
    );

    assert_eq!(snapshot.panes[1].pane_id, "pane-02");
    assert_eq!(snapshot.panes[1].agent_status, AgentStatus::Blocked);
    assert_eq!(snapshot.agents[1].agent.as_deref(), Some("codex"));
    assert_eq!(snapshot.agents[1].agent_status, AgentStatus::Blocked);
}

#[test]
fn events_v22_jsonl_fixture_deserializes_every_line_to_typed_events() {
    let path = protocol_fixtures_dir().join("events-v22.jsonl");
    let raw = std::fs::read_to_string(&path).expect("read events-v22.jsonl");

    let events: Vec<HerdrEvent> = raw
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let env: WireEventEnvelope =
                serde_json::from_str(line).expect("deserialize WireEventEnvelope line");
            env.into_typed()
        })
        .collect();

    assert_eq!(events.len(), 6);
    for ev in &events {
        assert!(
            !matches!(ev, HerdrEvent::Unknown { .. }),
            "recorded v22 event must not degrade to Unknown: {ev:?}"
        );
    }

    match &events[0] {
        HerdrEvent::PaneAgentDetected(ev) => {
            assert_eq!(ev.pane_id, "pane-01");
            assert_eq!(ev.agent.as_deref(), Some("claude"));
            assert!(!ev.released);
        }
        other => panic!("line 1 expected PaneAgentDetected, got {other:?}"),
    }

    match &events[1] {
        HerdrEvent::PaneAgentStatusChanged(ev) => {
            assert_eq!(ev.pane_id, "pane-01");
            assert_eq!(ev.agent_status, AgentStatus::Working);
        }
        other => panic!("line 2 expected PaneAgentStatusChanged(Working), got {other:?}"),
    }

    match &events[2] {
        HerdrEvent::PaneOutputChanged(ev) => {
            assert_eq!(ev.pane_id, "pane-01");
            assert_eq!(ev.revision, 43);
        }
        other => panic!("line 3 expected PaneOutputChanged, got {other:?}"),
    }

    match &events[3] {
        HerdrEvent::PaneAgentStatusChanged(ev) => {
            assert_eq!(ev.pane_id, "pane-01");
            assert_eq!(ev.agent_status, AgentStatus::Blocked);
            assert_eq!(
                ev.state_labels.get("reason").map(String::as_str),
                Some("awaiting_user_approval")
            );
        }
        other => panic!("line 4 expected PaneAgentStatusChanged(Blocked), got {other:?}"),
    }

    match &events[4] {
        HerdrEvent::PaneAgentStatusChanged(ev) => {
            assert_eq!(ev.pane_id, "pane-01");
            assert_eq!(ev.agent_status, AgentStatus::Done);
        }
        other => panic!("line 5 expected PaneAgentStatusChanged(Done), got {other:?}"),
    }

    match &events[5] {
        HerdrEvent::PaneOutputMatched(ev) => {
            assert_eq!(ev.pane_id, "pane-01");
            assert_eq!(ev.matched_line, "test result: ok. 12 passed; 0 failed");
            assert_eq!(ev.read.revision, 44);
            assert!(!ev.read.truncated);
        }
        other => panic!("line 6 expected PaneOutputMatched, got {other:?}"),
    }
}
