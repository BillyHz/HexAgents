use std::path::PathBuf;

use chrono::Utc;
use hexagents_domain::{
    AgentSession, AgentState, Artifact, ArtifactKind, Event, Run, RunStatus, Workspace,
    resolve_adapter_profile,
};
use hexagents_storage::{CURRENT_SCHEMA_VERSION, Storage, StorageError};
use rusqlite::Connection;
use serde_json::json;
use uuid::Uuid;

struct TempTestDir {
    path: PathBuf,
}

impl TempTestDir {
    fn new(prefix: &str) -> Self {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn db_path(&self) -> PathBuf {
        self.path.join("hexagents.db")
    }
}

impl Drop for TempTestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[test]
fn wal_mode_foreign_keys_and_idempotent_reopen_migrations() {
    let dir = TempTestDir::new("hexagents-wal-reopen");
    let db_path = dir.db_path();

    let ws_id = {
        let mut storage = Storage::open(&db_path).expect("initial open");
        let health = storage.health_check().expect("health check 1");
        assert!(health.ready);
        assert!(
            health.journal_mode.eq_ignore_ascii_case("wal"),
            "expected WAL journal mode, got {}",
            health.journal_mode
        );
        assert!(health.foreign_keys, "expected foreign_keys = ON");
        assert_eq!(health.schema_version, CURRENT_SCHEMA_VERSION);

        let ws = storage
            .upsert_workspace(&Workspace::new(
                "HexAgents",
                "/repos/HexAgents",
                Some("main".to_string()),
                None,
            ))
            .expect("insert workspace");

        // Foreign keys must reject orphan runs referencing a non-existent workspace.
        let orphan_run = Run::new("ws-does-not-exist", None, "claude", "hello");
        assert!(
            storage.create_run(&orphan_run).is_err(),
            "foreign_keys=ON must reject run referencing non-existent workspace"
        );

        ws.id
    };

    // Re-open the same database file to verify migrations are idempotent and state survives.
    let storage = Storage::open(&db_path).expect("reopen sqlite db");
    let health = storage.health_check().expect("health check 2");
    assert!(health.ready);
    assert!(health.journal_mode.eq_ignore_ascii_case("wal"));
    assert!(health.foreign_keys);
    assert_eq!(health.schema_version, CURRENT_SCHEMA_VERSION);

    let loaded = storage
        .get_workspace_by_id(&ws_id)
        .expect("query workspace")
        .expect("workspace must persist across reopen");
    assert_eq!(loaded.name, "HexAgents");
    assert_eq!(loaded.root_path, "/repos/HexAgents");

    // Verify schema_migrations has exactly one row for CURRENT_SCHEMA_VERSION.
    let raw_conn = Connection::open(&db_path).expect("open raw sqlite connection");
    let migration_rows: i64 = raw_conn
        .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
        .expect("count migrations");
    assert_eq!(migration_rows, 1);
}

#[test]
fn full_run_lifecycle_and_reconstruction_ordering() {
    let dir = TempTestDir::new("hexagents-lifecycle");
    let mut storage = Storage::open(dir.db_path()).expect("open storage");

    // 1. Upsert workspace twice on same root_path: ID and created_at must remain stable.
    let ws1 = storage
        .upsert_workspace(&Workspace::new(
            "HexAgents",
            "/repos/HexAgents",
            Some("feat/m1".to_string()),
            None,
        ))
        .expect("upsert workspace 1");
    let ws2 = storage
        .upsert_workspace(&Workspace::new(
            "HexAgents-Updated",
            "/repos/HexAgents",
            None,
            Some("herdr-ws-42".to_string()),
        ))
        .expect("upsert workspace 2");
    assert_eq!(ws2.id, ws1.id);
    assert_eq!(ws2.created_at, ws1.created_at);
    assert_eq!(ws2.name, "HexAgents-Updated");
    assert_eq!(ws2.branch.as_deref(), Some("feat/m1"));
    assert_eq!(ws2.herdr_workspace_id.as_deref(), Some("herdr-ws-42"));

    // 2. Create run.
    let run = storage
        .create_run(&Run::new(&ws2.id, None, "claude", "Run workspace tests"))
        .expect("create run");

    // 3. Upsert agent session and transition its state.
    let profile = resolve_adapter_profile("claude");
    let mut session = AgentSession::new(&run.id, "claude", "pane-01", profile.capabilities);
    storage
        .upsert_agent_session(&session)
        .expect("insert session");
    session.state = session.state.transition_to(AgentState::Working).unwrap();
    session.session_ref = Some("claude-sess-123".to_string());
    session.updated_at = Utc::now();
    storage
        .upsert_agent_session(&session)
        .expect("update session");

    // 4. Append multiple ordered events.
    let ev_kinds = [
        "run.started",
        "session.starting",
        "prompt.sent",
        "session.state_changed",
        "artifact.saved",
        "run.completed",
    ];
    let mut prev_seq = 0;
    for (idx, kind) in ev_kinds.iter().enumerate() {
        let ev = storage
            .append_event(&Event::new(
                Some(ws2.id.clone()),
                Some(run.id.clone()),
                Some(session.id.clone()),
                *kind,
                &json!({ "step": idx, "kind": kind }),
            ))
            .expect("append event");
        assert!(ev.seq > prev_seq, "event seq must be strictly monotonic");
        prev_seq = ev.seq;
    }

    // 5. Add artifacts.
    let art_log = storage
        .add_artifact(&Artifact::new(
            &run.id,
            ArtifactKind::Log,
            "running 12 tests\ntest result: ok.",
        ))
        .expect("add log artifact");
    let art_report = storage
        .add_artifact(&Artifact::new(
            &run.id,
            ArtifactKind::Report,
            "All checks passed.",
        ))
        .expect("add report artifact");

    // 6. Complete run.
    storage
        .update_run_status(&run.id, RunStatus::Completed, Some(Utc::now()), None)
        .expect("complete run");

    // 7. Reconstruct run and verify full fidelity.
    let reconstructed = storage.reconstruct_run(&run.id).expect("reconstruct run");
    assert_eq!(reconstructed.run.id, run.id);
    assert_eq!(reconstructed.run.status, RunStatus::Completed);
    assert!(reconstructed.run.finished_at.is_some());
    assert_eq!(
        reconstructed.workspace.as_ref().map(|w| w.id.as_str()),
        Some(ws2.id.as_str())
    );

    assert_eq!(reconstructed.sessions.len(), 1);
    assert_eq!(reconstructed.sessions[0].id, session.id);
    assert_eq!(reconstructed.sessions[0].state, AgentState::Working);
    assert_eq!(
        reconstructed.sessions[0].session_ref.as_deref(),
        Some("claude-sess-123")
    );
    assert_eq!(reconstructed.sessions[0].capabilities, profile.capabilities);

    let reconstructed_kinds: Vec<&str> = reconstructed
        .events
        .iter()
        .map(|e| e.kind.as_str())
        .collect();
    assert_eq!(reconstructed_kinds, ev_kinds);
    for pair in reconstructed.events.windows(2) {
        assert!(pair[1].seq > pair[0].seq);
    }

    assert_eq!(reconstructed.artifacts.len(), 2);
    assert!(
        reconstructed
            .artifacts
            .iter()
            .any(|a| a.id == art_log.id && a.kind == ArtifactKind::Log)
    );
    assert!(
        reconstructed
            .artifacts
            .iter()
            .any(|a| a.id == art_report.id && a.kind == ArtifactKind::Report)
    );

    // Unknown run ID must return NotFound.
    assert!(matches!(
        storage.reconstruct_run("run-nonexistent"),
        Err(StorageError::NotFound(_))
    ));
}

#[test]
fn secrets_never_persist_in_reconstructed_state_sqlite_tables_or_raw_db_bytes() {
    let dir = TempTestDir::new("hexagents-secret-negative");
    let db_path = dir.db_path();

    let prompt_secret = "ghp_syntheticPromptSecret1234567890123456";
    let error_secret = "sk-ant-syntheticErrorSecret123456789012";
    let event_key_secret = "synthetic-nested-api-key-secret-999";
    let event_bearer_secret = "eyJhbGciOiJIUzI1NiJ9.syntheticEventPayload.sig999";
    let artifact_key_secret = "sk-proj-syntheticArtifactKey123456789012";
    let artifact_pw_secret = "synthetic-artifact-json-password-999";

    let all_secrets = [
        prompt_secret,
        error_secret,
        event_key_secret,
        event_bearer_secret,
        artifact_key_secret,
        artifact_pw_secret,
    ];

    let run_id = {
        let mut storage = Storage::open(&db_path).expect("open storage");
        let ws = storage
            .upsert_workspace(&Workspace::new("SecTest", "/repos/SecTest", None, None))
            .expect("upsert workspace");

        let run = storage
            .create_run(&Run::new(
                &ws.id,
                None,
                "claude",
                format!("Check repo using {prompt_secret}"),
            ))
            .expect("create run");

        storage
            .append_event(&Event::new(
                Some(ws.id.clone()),
                Some(run.id.clone()),
                None,
                "prompt.sent",
                &json!({
                    "nested": {
                        "api_key": event_key_secret,
                        "header": format!("Authorization: Bearer {event_bearer_secret}")
                    }
                }),
            ))
            .expect("append event");

        storage
            .add_artifact(&Artifact::new(
                &run.id,
                ArtifactKind::Log,
                format!(
                    "OPENAI_API_KEY={artifact_key_secret}\n{{\"password\":\"{artifact_pw_secret}\"}}"
                ),
            ))
            .expect("add artifact");

        storage
            .update_run_status(
                &run.id,
                RunStatus::Failed,
                Some(Utc::now()),
                Some(&format!("upstream auth failed for {error_secret}")),
            )
            .expect("update run status");

        // 1. Check reconstructed run object.
        let reconstructed = storage.reconstruct_run(&run.id).expect("reconstruct run");
        let serialized = serde_json::to_string(&reconstructed).expect("serialize reconstructed");
        for secret in all_secrets {
            assert!(
                !serialized.contains(secret),
                "secret '{secret}' leaked in reconstructed run JSON: {serialized}"
            );
        }

        run.id
    };

    // 2. Check raw SQLite queries across runs, events, and artifacts tables.
    let raw_conn = Connection::open(&db_path).expect("open raw sqlite connection");
    let (raw_prompt, raw_error): (String, Option<String>) = raw_conn
        .query_row(
            "SELECT prompt, error_message FROM runs WHERE id = ?1",
            [&run_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("query raw run");
    let raw_event_payload: String = raw_conn
        .query_row(
            "SELECT payload_json FROM events WHERE run_id = ?1 LIMIT 1",
            [&run_id],
            |r| r.get(0),
        )
        .expect("query raw event");
    let raw_artifact_content: String = raw_conn
        .query_row(
            "SELECT content FROM artifacts WHERE run_id = ?1 LIMIT 1",
            [&run_id],
            |r| r.get(0),
        )
        .expect("query raw artifact");

    let combined_sql = format!(
        "{raw_prompt}\n{}\n{raw_event_payload}\n{raw_artifact_content}",
        raw_error.unwrap_or_default()
    );
    for secret in all_secrets {
        assert!(
            !combined_sql.contains(secret),
            "secret '{secret}' found in raw SQLite table columns"
        );
    }
    drop(raw_conn);

    // 3. Scan raw bytes of the .db file and any sibling -wal / -shm files on disk.
    for entry in std::fs::read_dir(&dir.path).expect("read temp db dir") {
        let entry = entry.expect("dir entry");
        if entry.path().is_file() {
            let bytes = std::fs::read(entry.path()).expect("read sqlite file bytes");
            let lossy = String::from_utf8_lossy(&bytes);
            for secret in all_secrets {
                assert!(
                    !lossy.contains(secret),
                    "secret '{secret}' found in raw file bytes of {}",
                    entry.path().display()
                );
            }
        }
    }
}
