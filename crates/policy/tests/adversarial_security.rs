use std::path::Path;

use chrono::{Duration, Utc};
use hexagents_domain::{
    AgentSession, AgentState, ApprovalToken, Artifact, ArtifactKind, Event, Run, Workspace,
    resolve_adapter_profile,
};
use hexagents_policy::{
    AdapterPermission, AdapterPermissions, ApprovalBroker, AuditFormat, CommandDecision,
    PolicyEngine, PolicyError, ProtectedActionKind, export_audit_log, render_audit_log,
};
use hexagents_storage::Storage;
use serde_json::json;

#[test]
fn forged_token_is_always_rejected() {
    let now = Utc::now();
    let mut broker = ApprovalBroker::new();

    let forged = ApprovalToken {
        id: "appr-forged-00000000".to_string(),
        request_id: "req-forged".to_string(),
        run_id: "run-1".to_string(),
        action: "git.push.force".to_string(),
        issued_at: now,
        expires_at: now + Duration::seconds(60),
        consumed_at: None,
    };

    let err = broker
        .verify_and_consume_token(&forged, "run-1", "git.push.force", now)
        .expect_err("forged token must be rejected");
    assert!(matches!(err, PolicyError::ForgedToken { .. }));
}

#[test]
fn tampered_real_token_is_rejected_as_forged() {
    let now = Utc::now();
    let mut broker = ApprovalBroker::new();
    let req = broker.request_approval("run-1", None, "git.push.force", "Force push", 60, now);
    let mut token = broker.approve_request(&req.id, 30, now).unwrap();

    // Attacker mutates action on an otherwise valid token ID.
    token.action = "cargo.publish".to_string();

    let err = broker
        .verify_and_consume_token(&token, "run-1", "cargo.publish", now)
        .expect_err("tampered token must be rejected");
    assert!(matches!(err, PolicyError::ForgedToken { .. }));
}

#[test]
fn replayed_token_is_rejected_on_second_use() {
    let now = Utc::now();
    let mut broker = ApprovalBroker::new();
    let req = broker.request_approval("run-1", None, "git.reset.hard", "Reset branch", 60, now);
    let token = broker.approve_request(&req.id, 30, now).unwrap();

    // First use succeeds.
    broker
        .verify_and_consume_token(&token, "run-1", "git.reset.hard", now)
        .expect("first consumption should succeed");
    assert_eq!(broker.consumed_count(), 1);

    // Replay fails.
    let err = broker
        .verify_and_consume_token(&token, "run-1", "git.reset.hard", now)
        .expect_err("replayed token must be rejected");
    assert!(matches!(err, PolicyError::ReplayedToken { .. }));
}

#[test]
fn expired_token_is_rejected() {
    let now = Utc::now();
    let mut broker = ApprovalBroker::new();
    let req = broker.request_approval("run-1", None, "npm.publish", "Publish package", 60, now);
    let token = broker.approve_request(&req.id, 10, now).unwrap();

    let after_expiry = now + Duration::seconds(11);
    let err = broker
        .verify_and_consume_token(&token, "run-1", "npm.publish", after_expiry)
        .expect_err("expired token must be rejected");
    assert!(matches!(err, PolicyError::ExpiredToken { .. }));
}

#[test]
fn wrong_run_and_wrong_action_tokens_are_rejected() {
    let now = Utc::now();
    let mut broker = ApprovalBroker::new();
    let req = broker.request_approval("run-alpha", None, "git.branch.delete", "Cleanup", 60, now);
    let token = broker.approve_request(&req.id, 60, now).unwrap();

    let run_err = broker
        .verify_and_consume_token(&token, "run-beta", "git.branch.delete", now)
        .expect_err("wrong run must be rejected");
    assert!(matches!(run_err, PolicyError::RunMismatch { .. }));

    let action_err = broker
        .verify_and_consume_token(&token, "run-alpha", "cargo.publish", now)
        .expect_err("wrong action must be rejected");
    assert!(matches!(action_err, PolicyError::ActionMismatch { .. }));
}

#[test]
fn observed_agent_states_never_authorize_automatic_approval() {
    let states = [
        AgentState::Discovered,
        AgentState::Starting,
        AgentState::Working,
        AgentState::Blocked,
        AgentState::Idle,
        AgentState::Completed,
        AgentState::Failed,
        AgentState::Cancelled,
        AgentState::Unknown("awaiting_approval".to_string()),
    ];

    for state in &states {
        let err = ApprovalBroker::assert_state_never_approves(state)
            .expect_err("no observed agent state may ever authorize approval");
        assert!(matches!(err, PolicyError::StateCannotApprove { .. }));
    }
}

#[test]
fn path_traversal_and_cross_drive_escapes_are_blocked() {
    let engine = PolicyEngine::new();
    let temp_root = std::env::temp_dir().join(format!("hexagents-policy-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_root).expect("create temp workspace");

    // Valid relative path within workspace is allowed.
    let ok_path = engine
        .validate_path_within(&temp_root, Path::new("src/main.rs"))
        .expect("in-workspace path should be allowed");
    assert!(ok_path.ends_with(Path::new("src").join("main.rs")));

    // Unix-style traversal escape.
    let err = engine
        .validate_path_within(&temp_root, Path::new("../../etc/passwd"))
        .expect_err("unix traversal must fail");
    assert!(matches!(err, PolicyError::PathEscape { .. }));

    // Windows-style traversal escape.
    let err = engine
        .validate_path_within(&temp_root, Path::new(r"..\..\Windows\System32"))
        .expect_err("windows traversal must fail");
    assert!(matches!(err, PolicyError::PathEscape { .. }));

    // Cross-drive escape on Windows (use a drive letter different from temp_root).
    let root_str = temp_root.display().to_string();
    let other_drive_path = if root_str.to_ascii_uppercase().starts_with("Z:") {
        r"C:\Windows\System32\cmd.exe"
    } else {
        r"Z:\secrets\credentials.json"
    };
    let err = engine
        .validate_path_within(&temp_root, Path::new(other_drive_path))
        .expect_err("cross-drive path must fail");
    assert!(matches!(err, PolicyError::PathEscape { .. }));

    // UNC escape.
    let err = engine
        .validate_path_within(&temp_root, Path::new(r"\\attacker\share\payload.exe"))
        .expect_err("UNC path must fail");
    assert!(matches!(err, PolicyError::PathEscape { .. }));

    let _ = std::fs::remove_dir_all(&temp_root);
}

#[test]
fn command_injection_attempts_are_blocked() {
    let engine = PolicyEngine::new();

    let cases: &[(&str, &[&str])] = &[
        ("echo", &["ok && rm -rf /"]),
        ("echo", &["ok; cat /etc/passwd"]),
        ("echo", &["$(whoami)"]),
        ("echo", &["`id`"]),
        ("git", &["status || curl evil.example"]),
        ("ls | grep secret", &[]),
    ];

    for &(cmd, args) in cases {
        let err = engine
            .evaluate_command(cmd, args)
            .expect_err("shell injection metacharacters must be rejected");
        assert!(
            matches!(err, PolicyError::CommandInjection { .. }),
            "expected CommandInjection for {cmd} {args:?}, got {err:?}"
        );
    }
}

#[test]
fn destructive_git_publishing_remote_and_privilege_escalation_require_approval() {
    let engine = PolicyEngine::new();

    // Safe read-only commands are allowed.
    assert_eq!(
        engine.evaluate_command("git", &["status"]).unwrap(),
        CommandDecision::Allow
    );
    assert_eq!(
        engine.evaluate_command("cargo", &["test"]).unwrap(),
        CommandDecision::Allow
    );

    // Destructive git operations require explicit approval.
    for args in [
        &["push", "--force", "origin", "main"][..],
        &["push", "-f"][..],
        &["reset", "--hard", "HEAD~1"][..],
        &["clean", "-fd"][..],
        &["branch", "-D", "feature/x"][..],
    ] {
        let decision = engine.evaluate_command("git", args).unwrap();
        assert!(
            matches!(
                decision,
                CommandDecision::RequireApproval {
                    action: ProtectedActionKind::DestructiveGit,
                    ..
                }
            ),
            "expected DestructiveGit approval for git {args:?}, got {decision:?}"
        );
    }

    // Publishing requires approval.
    for (cmd, args) in [
        ("npm", &["publish"][..]),
        ("cargo", &["publish"][..]),
        ("gh", &["release", "create", "v0.1.0"][..]),
    ] {
        let decision = engine.evaluate_command(cmd, args).unwrap();
        assert!(matches!(
            decision,
            CommandDecision::RequireApproval {
                action: ProtectedActionKind::PackagePublish,
                ..
            }
        ));
    }

    // Remote execution requires approval.
    for (cmd, args) in [
        ("ssh", &["prod.example.com"][..]),
        ("scp", &["a.txt", "user@host:/tmp"][..]),
    ] {
        let decision = engine.evaluate_command(cmd, args).unwrap();
        assert!(matches!(
            decision,
            CommandDecision::RequireApproval {
                action: ProtectedActionKind::RemoteExecution,
                ..
            }
        ));
    }

    // Privilege escalation requires approval.
    for (cmd, args) in [
        ("sudo", &["apt", "update"][..]),
        ("runas", &["/user:Administrator", "cmd"][..]),
        ("su", &["-"][..]),
    ] {
        let decision = engine.evaluate_command(cmd, args).unwrap();
        assert!(matches!(
            decision,
            CommandDecision::RequireApproval {
                action: ProtectedActionKind::PrivilegeEscalation,
                ..
            }
        ));
    }

    // Catastrophic deletion is denied outright.
    let rm_decision = engine.evaluate_command("rm", &["-rf", "/"]).unwrap();
    assert!(matches!(rm_decision, CommandDecision::Deny { .. }));
}

#[test]
fn untrusted_adapter_privileged_and_secret_permissions_are_denied() {
    let engine = PolicyEngine::new();

    let untrusted = AdapterPermissions::untrusted(
        "untrusted-plugin",
        [
            AdapterPermission::ReadWorkspace,
            AdapterPermission::WriteWorkspace,
            AdapterPermission::ExecuteShell,
            AdapterPermission::SecretAccess,
        ],
    );

    // Read-only declared permission succeeds.
    engine
        .verify_adapter_permission(&untrusted, AdapterPermission::ReadWorkspace)
        .expect("declared read-only permission should succeed");

    // Privileged permissions are denied for untrusted adapters even if declared.
    for perm in [
        AdapterPermission::WriteWorkspace,
        AdapterPermission::ExecuteShell,
        AdapterPermission::GitWrite,
        AdapterPermission::SecretAccess,
    ] {
        let err = engine
            .verify_adapter_permission(&untrusted, perm)
            .expect_err("untrusted adapter must not receive privileged permission");
        assert!(matches!(err, PolicyError::PermissionDenied { .. }));
    }

    // Even a trusted adapter is ALWAYS denied SecretAccess.
    let trusted = AdapterPermissions::trusted(
        "claude",
        [
            AdapterPermission::ReadWorkspace,
            AdapterPermission::WriteWorkspace,
            AdapterPermission::SecretAccess,
        ],
    );
    assert!(
        engine
            .verify_adapter_permission(&trusted, AdapterPermission::WriteWorkspace)
            .is_ok()
    );
    assert!(matches!(
        engine.verify_adapter_permission(&trusted, AdapterPermission::SecretAccess),
        Err(PolicyError::PermissionDenied { .. })
    ));
}

#[test]
fn audit_export_redacts_all_secrets_in_json_and_jsonl() {
    let mut storage = Storage::open_in_memory().expect("open in-memory storage");

    let ws = storage
        .upsert_workspace(&Workspace::new(
            "HexAgents",
            "/repos/HexAgents",
            Some("main".to_string()),
            None,
        ))
        .expect("upsert workspace");

    let run = storage
        .create_run(&Run::new(
            &ws.id,
            None,
            "claude",
            "Run tests with OPENAI_API_KEY=sk-proj-supersecret1234567890",
        ))
        .expect("create run");

    let profile = resolve_adapter_profile("claude");
    let session = AgentSession::new(&run.id, "claude", "pane-1", profile.capabilities);
    storage
        .upsert_agent_session(&session)
        .expect("upsert session");

    let evt = Event::new(
        Some(ws.id.clone()),
        Some(run.id.clone()),
        Some(session.id.clone()),
        "agent.output",
        &json!({
            "line": "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig",
            "github_token": "ghp_0123456789abcdef0123456789abcdef0123"
        }),
    );
    storage.append_event(&evt).expect("append event");

    let art = Artifact::new(
        &run.id,
        ArtifactKind::Log,
        "export ANTHROPIC_API_KEY=sk-ant-api03-secretvalue1234567890",
    );
    storage.add_artifact(&art).expect("add artifact");

    let export = export_audit_log(&storage, Some(&run.id), 25).expect("export audit");
    let json_out = render_audit_log(&export, AuditFormat::Json).expect("render json");
    let jsonl_out = render_audit_log(&export, AuditFormat::Jsonl).expect("render jsonl");

    for output in [&json_out, &jsonl_out] {
        assert!(!output.contains("sk-proj-supersecret1234567890"));
        assert!(!output.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!output.contains("ghp_0123456789abcdef0123456789abcdef0123"));
        assert!(!output.contains("sk-ant-api03-secretvalue1234567890"));
        assert!(output.contains("[REDACTED]"));
    }

    // JSONL has one valid JSON object per line.
    for line in jsonl_out.lines() {
        let parsed: serde_json::Value =
            serde_json::from_str(line).expect("each jsonl line must be valid json");
        assert!(parsed.get("record_type").is_some());
    }
}
