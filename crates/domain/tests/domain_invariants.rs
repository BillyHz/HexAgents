use std::path::PathBuf;

use chrono::{Duration, Utc};
use hexagents_domain::{
    AgentCapabilities, AgentState, ApprovalRequest, ApprovalStatus, ApprovalToken, DomainError,
    REDACTED_PLACEHOLDER, builtin_adapter_profiles, redact_json_string, redact_secrets,
    resolve_adapter_profile,
};
use serde_json::Value;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

fn all_agent_states() -> Vec<AgentState> {
    vec![
        AgentState::Discovered,
        AgentState::Starting,
        AgentState::Working,
        AgentState::Blocked,
        AgentState::Idle,
        AgentState::Completed,
        AgentState::Failed,
        AgentState::Cancelled,
        AgentState::Unknown("custom_wire_state".to_string()),
    ]
}

fn expected_transition_allowed(from: &AgentState, to: &AgentState) -> bool {
    if from.is_terminal() {
        return false;
    }
    if from == to {
        return true;
    }

    matches!(
        (from, to),
        (
            AgentState::Discovered,
            AgentState::Starting
                | AgentState::Failed
                | AgentState::Cancelled
                | AgentState::Unknown(_),
        ) | (
            AgentState::Starting,
            AgentState::Working
                | AgentState::Blocked
                | AgentState::Idle
                | AgentState::Failed
                | AgentState::Cancelled
                | AgentState::Unknown(_),
        ) | (
            AgentState::Working,
            AgentState::Blocked
                | AgentState::Idle
                | AgentState::Completed
                | AgentState::Failed
                | AgentState::Cancelled
                | AgentState::Unknown(_),
        ) | (
            AgentState::Blocked,
            AgentState::Working
                | AgentState::Idle
                | AgentState::Completed
                | AgentState::Failed
                | AgentState::Cancelled
                | AgentState::Unknown(_),
        ) | (
            AgentState::Idle,
            AgentState::Working
                | AgentState::Blocked
                | AgentState::Completed
                | AgentState::Failed
                | AgentState::Cancelled
                | AgentState::Unknown(_),
        ) | (
            AgentState::Unknown(_),
            AgentState::Starting
                | AgentState::Working
                | AgentState::Blocked
                | AgentState::Idle
                | AgentState::Completed
                | AgentState::Failed
                | AgentState::Cancelled
                | AgentState::Unknown(_),
        )
    )
}

#[test]
fn agent_state_exhaustive_transition_matrix() {
    let states = all_agent_states();

    for from in &states {
        for to in &states {
            let expected = expected_transition_allowed(from, to);
            assert_eq!(
                from.can_transition_to(to),
                expected,
                "unexpected can_transition_to({from} -> {to})"
            );

            let res = from.transition_to(to.clone());
            if expected {
                assert_eq!(
                    res.expect("allowed transition must succeed"),
                    *to,
                    "transition({from} -> {to}) must yield target state"
                );
            } else {
                match res {
                    Err(DomainError::InvalidStateTransition {
                        from: err_from,
                        to: err_to,
                    }) => {
                        assert_eq!(err_from, from.as_str());
                        assert_eq!(err_to, to.as_str());
                    }
                    other => panic!(
                        "disallowed transition ({from} -> {to}) must return InvalidStateTransition, got {other:?}"
                    ),
                }
            }
        }
    }
}

#[test]
fn agent_state_unknown_parsing_and_serde_roundtrip() {
    assert_eq!(AgentState::parse_normalized("done"), AgentState::Completed);
    assert_eq!(
        AgentState::parse_normalized("  COMPLETED "),
        AgentState::Completed
    );
    assert_eq!(
        AgentState::parse_normalized("canceled"),
        AgentState::Cancelled
    );
    assert_eq!(
        AgentState::parse_normalized("cancelled"),
        AgentState::Cancelled
    );
    assert_eq!(
        AgentState::parse_normalized(""),
        AgentState::Unknown(String::new())
    );
    assert_eq!(AgentState::Unknown(String::new()).as_str(), "unknown");
    assert_eq!(
        AgentState::parse_normalized("  awaiting_human_v3  "),
        AgentState::Unknown("awaiting_human_v3".to_string())
    );

    // Unknown can transition to another Unknown and recover into Working, but not back to Discovered.
    let unknown = AgentState::Unknown("v2_mystery".to_string());
    assert!(unknown.can_transition_to(&AgentState::Unknown("v3_mystery".to_string())));
    assert!(unknown.can_transition_to(&AgentState::Working));
    assert!(!unknown.can_transition_to(&AgentState::Discovered));

    for state in all_agent_states() {
        let json = serde_json::to_string(&state).expect("serialize AgentState");
        let parsed: AgentState = serde_json::from_str(&json).expect("deserialize AgentState");
        assert_eq!(parsed, state);
    }
}

#[test]
fn every_agent_state_variant_never_authorizes_auto_approval() {
    let mut states = all_agent_states();
    states.push(AgentState::Unknown(String::new()));
    states.push(AgentState::Unknown("approved".to_string()));
    states.push(AgentState::Unknown("auto_approve".to_string()));

    for state in states {
        assert!(
            !state.authorizes_auto_approval(),
            "Human Authority violation: AgentState::{state:?} must NEVER authorize auto-approval"
        );
    }
}

#[test]
fn approval_token_adversarial_checks_expiry_replay_action_and_run_binding() {
    let now = Utc::now();

    // 1. Pending request cannot issue a token.
    let mut req = ApprovalRequest::new(
        "run-alpha",
        Some("sess-1".to_string()),
        "git.push",
        "Push branch to origin",
        60,
        now,
    );
    assert!(matches!(
        ApprovalToken::issue(&req, 30, now),
        Err(DomainError::ApprovalRequestNotApproved { status, .. }) if status == "pending"
    ));

    // 2. Denied request cannot be re-approved or issue a token.
    let mut denied_req = ApprovalRequest::new("run-beta", None, "shell.exec", "Run rm", 60, now);
    denied_req.deny(now);
    assert_eq!(denied_req.status, ApprovalStatus::Denied);
    assert!(matches!(
        denied_req.approve(now),
        Err(DomainError::ApprovalRequestNotPending { status, .. }) if status == "denied"
    ));
    assert!(matches!(
        ApprovalToken::issue(&denied_req, 30, now),
        Err(DomainError::ApprovalRequestNotApproved { status, .. }) if status == "denied"
    ));

    // 3. Expired request fails approval and marks itself expired.
    let mut expired_req = ApprovalRequest::new("run-gamma", None, "git.push", "Push", 10, now);
    assert!(matches!(
        expired_req.approve(now + Duration::seconds(11)),
        Err(DomainError::ApprovalTokenExpired { .. })
    ));
    assert_eq!(expired_req.status, ApprovalStatus::Expired);

    // 4. Approved request issues token bound to request's run_id and action.
    req.approve(now).expect("approve pending request");
    assert!(matches!(
        ApprovalToken::issue(&req, 30, now + Duration::seconds(61)),
        Err(DomainError::ApprovalTokenExpired { .. })
    ));

    let mut token = ApprovalToken::issue(&req, 30, now).expect("issue token");
    assert_eq!(token.run_id, "run-alpha");
    assert_eq!(token.action, "git.push");
    assert_eq!(token.consumed_at, None);

    // 5. Mismatched action is rejected without consuming the token.
    assert!(matches!(
        token.validate_and_consume_for_run("run-alpha", "git.force_push", now),
        Err(DomainError::ApprovalTokenActionMismatch { expected, actual })
            if expected == "git.push" && actual == "git.force_push"
    ));
    assert_eq!(token.consumed_at, None);

    // 6. Mismatched run is rejected without consuming the token.
    assert!(matches!(
        token.validate_and_consume_for_run("run-other", "git.push", now),
        Err(DomainError::ApprovalTokenRunMismatch { expected, actual })
            if expected == "run-alpha" && actual == "run-other"
    ));
    assert_eq!(token.consumed_at, None);

    // 7. Exact boundary timestamp (now == expires_at) succeeds once.
    let at_expiry = now + Duration::seconds(30);
    token
        .validate_and_consume_for_run("run-alpha", "git.push", at_expiry)
        .expect("token valid at exact expiry boundary");
    assert_eq!(token.consumed_at, Some(at_expiry));

    // 8. Replay (second consumption) is always rejected.
    assert!(matches!(
        token.validate_and_consume_for_run("run-alpha", "git.push", at_expiry),
        Err(DomainError::ApprovalTokenAlreadyUsed { .. })
    ));
    assert!(matches!(
        token.validate_and_consume("git.push", at_expiry),
        Err(DomainError::ApprovalTokenAlreadyUsed { .. })
    ));

    // 9. Expired token is rejected without being consumed.
    let mut short_token = ApprovalToken::issue(&req, 0, now).expect("ttl clamps to 1s");
    assert_eq!(short_token.expires_at, now + Duration::seconds(1));
    assert!(matches!(
        short_token.validate_and_consume_for_run(
            "run-alpha",
            "git.push",
            now + Duration::seconds(2)
        ),
        Err(DomainError::ApprovalTokenExpired { .. })
    ));
    assert_eq!(short_token.consumed_at, None);

    // 10. Excessive TTL is clamped to 300s max.
    let clamped_token = ApprovalToken::issue(&req, 99999, now).expect("ttl clamps to 300s");
    assert_eq!(clamped_token.expires_at, now + Duration::seconds(300));
}

#[test]
fn agent_capabilities_honesty_for_builtin_and_unknown_adapters() {
    let profiles = builtin_adapter_profiles();
    assert_eq!(profiles.len(), 5);

    let claude = resolve_adapter_profile("claude");
    assert!(claude.known);
    assert_eq!(
        claude.capabilities,
        AgentCapabilities {
            interactive_pty: true,
            structured_events: true,
            state_reporting: true,
            session_resume: true,
            approval_detection: true,
            headless_execution: true,
            subagents: true,
        }
    );

    let codex = resolve_adapter_profile("codex");
    assert!(codex.known);
    assert_eq!(
        codex.capabilities,
        AgentCapabilities {
            interactive_pty: true,
            structured_events: true,
            state_reporting: true,
            session_resume: true,
            approval_detection: true,
            headless_execution: true,
            subagents: false,
        }
    );

    let opencode = resolve_adapter_profile("opencode");
    assert!(opencode.known);
    assert_eq!(
        opencode.capabilities,
        AgentCapabilities {
            interactive_pty: true,
            structured_events: true,
            state_reporting: true,
            session_resume: true,
            approval_detection: false,
            headless_execution: true,
            subagents: false,
        }
    );

    let cursor = resolve_adapter_profile("cursor");
    assert!(cursor.known);
    assert_eq!(
        cursor.capabilities,
        AgentCapabilities {
            interactive_pty: true,
            structured_events: false,
            state_reporting: true,
            session_resume: false,
            approval_detection: false,
            headless_execution: true,
            subagents: false,
        }
    );

    let generic = resolve_adapter_profile("generic-cli");
    assert!(generic.known);
    assert_eq!(
        generic.capabilities,
        AgentCapabilities {
            interactive_pty: true,
            structured_events: false,
            state_reporting: false,
            session_resume: false,
            approval_detection: false,
            headless_execution: false,
            subagents: false,
        }
    );

    for unknown_key in ["unregistered-agent-v9", "   ", ""] {
        let unknown = resolve_adapter_profile(unknown_key);
        assert!(!unknown.known);
        assert_eq!(
            unknown.capabilities,
            AgentCapabilities {
                interactive_pty: true,
                structured_events: false,
                state_reporting: false,
                session_resume: false,
                approval_detection: false,
                headless_execution: false,
                subagents: false,
            }
        );
    }
}

#[test]
fn redaction_strips_all_secrets_from_terminal_fixture() {
    let sample_path = fixtures_dir()
        .join("terminal")
        .join("secret-redaction-sample.txt");
    let raw = std::fs::read_to_string(&sample_path).expect("read secret-redaction-sample.txt");
    let redacted = redact_secrets(&raw);

    let forbidden_secrets = [
        "sk-proj-synthetic0000000000000000000000",
        "sk-ant-api03-synthetic000000000000000000",
        "ghp_000000000000000000000000000000000000",
        "AKIAIOSFODNN7EXAMPLE",
        "AIzaSySyntheticTestValue000000000000",
        "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.synthetic.signature",
        "synthetic-password-value",
        "synthetic-secret-value",
    ];

    for secret in forbidden_secrets {
        assert!(
            !redacted.contains(secret),
            "secret '{secret}' leaked after redact_secrets:\n{redacted}"
        );
    }

    assert!(redacted.contains("OPENAI_API_KEY=[REDACTED]"));
    assert!(redacted.contains("ANTHROPIC_API_KEY=[REDACTED]"));
    assert!(redacted.contains("GITHUB_TOKEN=[REDACTED]"));
    assert!(redacted.contains("AWS_ACCESS_KEY_ID=[REDACTED]"));
    assert!(redacted.contains("GEMINI_API_KEY=[REDACTED]"));
    assert!(redacted.contains("Authorization: Bearer [REDACTED]"));
    assert!(redacted.contains(r#""password":"[REDACTED]""#));
    assert!(redacted.contains(r#""secret":"[REDACTED]""#));
}

#[test]
fn redaction_handles_multi_secret_lines_nested_json_and_preserves_benign_text() {
    // Multi-secret single line.
    let multi = "OPENAI_API_KEY=sk-proj-abc1234567890xyz Authorization: Bearer tok_abc123456789 ghp_1234567890abcdef1234567890abcdef1234";
    let multi_redacted = redact_secrets(multi);
    assert!(!multi_redacted.contains("sk-proj-abc1234567890xyz"));
    assert!(!multi_redacted.contains("tok_abc123456789"));
    assert!(!multi_redacted.contains("ghp_1234567890abcdef1234567890abcdef1234"));
    assert_eq!(multi_redacted.matches(REDACTED_PLACEHOLDER).count(), 3);

    // Nested JSON objects & arrays.
    let nested_json = r#"{
        "run_id": "run-123",
        "count": 42,
        "ok": true,
        "credentials": {
            "api_key": "raw-api-key-value",
            "nested": {
                "db_password": "raw-db-password",
                "client_secret": "raw-client-secret",
                "custom_token": "raw-custom-token"
            }
        },
        "logs": [
            "safe line",
            "embedded token github_pat_11ABCDEFG0123456789_synthetic",
            "Authorization: Bearer jwt.part.signature123"
        ]
    }"#;
    let redacted_json_str = redact_json_string(nested_json);
    for leaked in [
        "raw-api-key-value",
        "raw-db-password",
        "raw-client-secret",
        "raw-custom-token",
        "github_pat_11ABCDEFG0123456789_synthetic",
        "jwt.part.signature123",
    ] {
        assert!(
            !redacted_json_str.contains(leaked),
            "nested JSON leaked '{leaked}': {redacted_json_str}"
        );
    }
    let parsed: Value = serde_json::from_str(&redacted_json_str).expect("valid redacted JSON");
    assert_eq!(parsed["run_id"], "run-123");
    assert_eq!(parsed["count"], 42);
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["credentials"]["api_key"], REDACTED_PLACEHOLDER);
    assert_eq!(
        parsed["credentials"]["nested"]["db_password"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(
        parsed["credentials"]["nested"]["client_secret"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(
        parsed["credentials"]["nested"]["custom_token"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(parsed["logs"][0], "safe line");
    assert_eq!(parsed["logs"][1], "embedded token [REDACTED]");
    assert_eq!(parsed["logs"][2], "Authorization: Bearer [REDACTED]");

    // Non-JSON string falls back to plain-text redaction.
    let fallback = redact_json_string("not-json ghp_fallbackSecret1234567890123456");
    assert!(!fallback.contains("ghp_fallbackSecret1234567890123456"));
    assert!(fallback.contains(REDACTED_PLACEHOLDER));

    // Benign terminal output fixture and benign code are not mangled.
    let benign_path = fixtures_dir()
        .join("terminal")
        .join("claude-session-output.txt");
    let benign_fixture =
        std::fs::read_to_string(&benign_path).expect("read claude-session-output.txt");
    assert_eq!(redact_secrets(&benign_fixture), benign_fixture);

    let benign_code =
        "fn sum(a: i32, b: i32) -> i32 { let sk-1 = a + b; println!(\"AKIA {}\", sk-1); }";
    assert_eq!(redact_secrets(benign_code), benign_code);
}
