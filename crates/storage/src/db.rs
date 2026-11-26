use std::path::{Path, PathBuf};
use std::str::FromStr;

use chrono::{DateTime, Utc};
use hexagents_domain::{
    AgentCapabilities, AgentSession, AgentState, Artifact, ArtifactKind, Event, Run, RunStatus,
    Workspace, redact_json_string, redact_secrets,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::{Result, StorageError};

/// Current SQLite schema migration version.
pub const CURRENT_SCHEMA_VERSION: i64 = 1;

const SCHEMA_V1_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    root_path TEXT NOT NULL UNIQUE,
    branch TEXT,
    herdr_workspace_id TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY,
    task_id TEXT,
    workspace_id TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
    agent_key TEXT NOT NULL,
    status TEXT NOT NULL,
    prompt TEXT NOT NULL,
    started_at TEXT NOT NULL,
    finished_at TEXT,
    error_message TEXT
);

CREATE TABLE IF NOT EXISTS agent_sessions (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    agent_key TEXT NOT NULL,
    pane_id TEXT NOT NULL,
    session_ref TEXT,
    state TEXT NOT NULL,
    capabilities_json TEXT NOT NULL,
    started_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    workspace_id TEXT REFERENCES workspaces(id) ON DELETE SET NULL,
    run_id TEXT REFERENCES runs(id) ON DELETE CASCADE,
    session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
    kind TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    timestamp TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS artifacts (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_runs_workspace_started
    ON runs (workspace_id, started_at DESC);
CREATE INDEX IF NOT EXISTS idx_sessions_run
    ON agent_sessions (run_id);
CREATE INDEX IF NOT EXISTS idx_events_run_seq
    ON events (run_id, seq ASC);
CREATE INDEX IF NOT EXISTS idx_events_workspace_seq
    ON events (workspace_id, seq ASC);
CREATE INDEX IF NOT EXISTS idx_artifacts_run_created
    ON artifacts (run_id, created_at ASC);
"#;

/// Diagnostic report for SQLite storage readiness.
#[derive(Debug, Clone, Serialize)]
pub struct StorageHealth {
    pub db_path: String,
    pub journal_mode: String,
    pub foreign_keys: bool,
    pub schema_version: i64,
    pub ready: bool,
}

/// Complete durable reconstruction of a [`Run`] with its workspace, sessions,
/// ordered event stream, and persisted artifacts.
#[derive(Debug, Clone, Serialize)]
pub struct ReconstructedRun {
    pub run: Run,
    pub workspace: Option<Workspace>,
    pub sessions: Vec<AgentSession>,
    pub events: Vec<Event>,
    pub artifacts: Vec<Artifact>,
}

/// SQLite-backed repository for HexAgents durable state.
pub struct Storage {
    conn: Connection,
    db_path: Option<PathBuf>,
}

impl Storage {
    /// Opens (or creates) a file-backed SQLite database in WAL mode and runs
    /// idempotent schema migrations.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let conn = Connection::open(&path)?;
        let mut storage = Self {
            conn,
            db_path: Some(path),
        };
        storage.configure_connection()?;
        storage.run_migrations()?;
        Ok(storage)
    }

    /// Opens an in-memory SQLite database (useful for isolated unit tests).
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let mut storage = Self {
            conn,
            db_path: None,
        };
        storage.configure_connection()?;
        storage.run_migrations()?;
        Ok(storage)
    }

    /// Returns the file path of the database, or `None` if in-memory.
    pub fn db_path(&self) -> Option<&Path> {
        self.db_path.as_deref()
    }

    fn configure_connection(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;",
        )?;
        Ok(())
    }

    fn run_migrations(&mut self) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(SCHEMA_V1_SQL)?;

        let applied: Option<i64> = tx
            .query_row(
                "SELECT version FROM schema_migrations WHERE version = ?1",
                params![CURRENT_SCHEMA_VERSION],
                |row| row.get(0),
            )
            .optional()?;

        if applied.is_none() {
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
                params![CURRENT_SCHEMA_VERSION, Utc::now().to_rfc3339()],
            )?;
        }

        tx.commit()?;
        Ok(())
    }

    /// Inspects SQLite pragmas and migration version for `hexagents doctor`.
    pub fn health_check(&self) -> Result<StorageHealth> {
        let journal_mode: String = self
            .conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        let fk_int: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
        let schema_version: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )?;

        let is_file_backed = self.db_path.is_some();
        let wal_ok = !is_file_backed || journal_mode.eq_ignore_ascii_case("wal");
        let ready = wal_ok && fk_int == 1 && schema_version >= CURRENT_SCHEMA_VERSION;

        Ok(StorageHealth {
            db_path: self
                .db_path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| ":memory:".to_string()),
            journal_mode,
            foreign_keys: fk_int == 1,
            schema_version,
            ready,
        })
    }

    /// Inserts a workspace or updates an existing one matched by `root_path`.
    ///
    /// Returns the canonical stored [`Workspace`] (preserving the original `id`
    /// and `created_at` when updating an existing workspace).
    pub fn upsert_workspace(&mut self, workspace: &Workspace) -> Result<Workspace> {
        let now = workspace.updated_at.to_rfc3339();
        self.conn.execute(
            "INSERT INTO workspaces (id, name, root_path, branch, herdr_workspace_id, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(root_path) DO UPDATE SET
                 name = excluded.name,
                 branch = COALESCE(excluded.branch, workspaces.branch),
                 herdr_workspace_id = COALESCE(excluded.herdr_workspace_id, workspaces.herdr_workspace_id),
                 updated_at = excluded.updated_at",
            params![
                workspace.id,
                workspace.name,
                workspace.root_path,
                workspace.branch,
                workspace.herdr_workspace_id,
                workspace.created_at.to_rfc3339(),
                now,
            ],
        )?;

        self.get_workspace_by_path(&workspace.root_path)?
            .ok_or_else(|| {
                StorageError::NotFound(format!(
                    "workspace '{}' not found after upsert",
                    workspace.root_path
                ))
            })
    }

    /// Fetches a workspace by its primary ID.
    pub fn get_workspace_by_id(&self, id: &str) -> Result<Option<Workspace>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, root_path, branch, herdr_workspace_id, created_at, updated_at
             FROM workspaces WHERE id = ?1",
        )?;
        stmt.query_row(params![id], row_to_workspace)
            .optional()?
            .transpose()
    }

    /// Fetches a workspace by its canonical `root_path`.
    pub fn get_workspace_by_path(&self, root_path: &str) -> Result<Option<Workspace>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, root_path, branch, herdr_workspace_id, created_at, updated_at
             FROM workspaces WHERE root_path = ?1",
        )?;
        stmt.query_row(params![root_path], row_to_workspace)
            .optional()?
            .transpose()
    }

    /// Lists all registered workspaces ordered by most recently updated first.
    pub fn list_workspaces(&self) -> Result<Vec<Workspace>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, root_path, branch, herdr_workspace_id, created_at, updated_at
             FROM workspaces
             ORDER BY updated_at DESC, name ASC",
        )?;
        let rows = stmt.query_map([], row_to_workspace)?;
        let mut workspaces = Vec::new();
        for row in rows {
            workspaces.push(row??);
        }
        Ok(workspaces)
    }

    /// Persists a new [`Run`], redacting any secrets in `prompt` and `error_message`.
    pub fn create_run(&mut self, run: &Run) -> Result<Run> {
        let redacted_prompt = redact_secrets(&run.prompt);
        let redacted_error = run.error_message.as_deref().map(redact_secrets);

        self.conn.execute(
            "INSERT INTO runs (id, task_id, workspace_id, agent_key, status, prompt, started_at, finished_at, error_message)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                run.id,
                run.task_id,
                run.workspace_id,
                run.agent_key,
                run.status.as_str(),
                redacted_prompt,
                run.started_at.to_rfc3339(),
                run.finished_at.map(|dt| dt.to_rfc3339()),
                redacted_error,
            ],
        )?;

        Ok(Run {
            prompt: redacted_prompt,
            error_message: redacted_error,
            ..run.clone()
        })
    }

    /// Updates a run's status, optional `finished_at` timestamp, and optional redacted `error_message`.
    pub fn update_run_status(
        &mut self,
        run_id: &str,
        status: RunStatus,
        finished_at: Option<DateTime<Utc>>,
        error_message: Option<&str>,
    ) -> Result<()> {
        let redacted_error = error_message.map(redact_secrets);
        let updated = self.conn.execute(
            "UPDATE runs
             SET status = ?1,
                 finished_at = COALESCE(?2, finished_at),
                 error_message = COALESCE(?3, error_message)
             WHERE id = ?4",
            params![
                status.as_str(),
                finished_at.map(|dt| dt.to_rfc3339()),
                redacted_error,
                run_id,
            ],
        )?;

        if updated == 0 {
            return Err(StorageError::NotFound(format!("run '{run_id}'")));
        }
        Ok(())
    }

    /// Fetches a single [`Run`] by ID.
    pub fn get_run(&self, run_id: &str) -> Result<Option<Run>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, task_id, workspace_id, agent_key, status, prompt, started_at, finished_at, error_message
             FROM runs WHERE id = ?1",
        )?;
        stmt.query_row(params![run_id], row_to_run)
            .optional()?
            .transpose()
    }

    /// Lists runs ordered by `started_at DESC` with a bounded `limit`.
    pub fn list_runs(&self, limit: usize) -> Result<Vec<Run>> {
        let clamped_limit = limit.clamp(1, 500) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, task_id, workspace_id, agent_key, status, prompt, started_at, finished_at, error_message
             FROM runs
             ORDER BY started_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![clamped_limit], row_to_run)?;
        let mut runs = Vec::new();
        for row in rows {
            runs.push(row??);
        }
        Ok(runs)
    }

    /// Inserts or updates an [`AgentSession`] record.
    pub fn upsert_agent_session(&mut self, session: &AgentSession) -> Result<()> {
        let capabilities_json = serde_json::to_string(&session.capabilities)?;
        self.conn.execute(
            "INSERT INTO agent_sessions (id, run_id, agent_key, pane_id, session_ref, state, capabilities_json, started_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                 pane_id = excluded.pane_id,
                 session_ref = COALESCE(excluded.session_ref, agent_sessions.session_ref),
                 state = excluded.state,
                 capabilities_json = excluded.capabilities_json,
                 updated_at = excluded.updated_at",
            params![
                session.id,
                session.run_id,
                session.agent_key,
                session.pane_id,
                session.session_ref,
                session.state.as_str(),
                capabilities_json,
                session.started_at.to_rfc3339(),
                session.updated_at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    /// Lists all [`AgentSession`] records associated with `run_id`.
    pub fn get_sessions_for_run(&self, run_id: &str) -> Result<Vec<AgentSession>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run_id, agent_key, pane_id, session_ref, state, capabilities_json, started_at, updated_at
             FROM agent_sessions
             WHERE run_id = ?1
             ORDER BY started_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], row_to_session)?;
        let mut sessions = Vec::new();
        for row in rows {
            sessions.push(row??);
        }
        Ok(sessions)
    }

    /// Appends an immutable [`Event`] to the event log after redacting secrets
    /// from `payload_json`. Returns the stored event with its assigned monotonic `seq`.
    pub fn append_event(&mut self, event: &Event) -> Result<Event> {
        let redacted_payload = redact_json_string(&event.payload_json);

        self.conn.execute(
            "INSERT INTO events (id, workspace_id, run_id, session_id, kind, payload_json, timestamp)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                event.id,
                event.workspace_id,
                event.run_id,
                event.session_id,
                event.kind,
                redacted_payload,
                event.timestamp.to_rfc3339(),
            ],
        )?;

        let seq = self.conn.last_insert_rowid();
        Ok(Event {
            seq,
            payload_json: redacted_payload,
            ..event.clone()
        })
    }

    /// Lists all events for `run_id` ordered monotonically by `seq ASC`.
    pub fn list_events_for_run(&self, run_id: &str) -> Result<Vec<Event>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, seq, workspace_id, run_id, session_id, kind, payload_json, timestamp
             FROM events
             WHERE run_id = ?1
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![run_id], row_to_event)?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row??);
        }
        Ok(events)
    }

    /// Lists recent events for a workspace ordered by `seq ASC`.
    pub fn list_events_for_workspace(
        &self,
        workspace_id: &str,
        limit: usize,
    ) -> Result<Vec<Event>> {
        let clamped_limit = limit.clamp(1, 1000) as i64;
        let mut stmt = self.conn.prepare(
            "SELECT id, seq, workspace_id, run_id, session_id, kind, payload_json, timestamp
             FROM events
             WHERE workspace_id = ?1
             ORDER BY seq ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![workspace_id, clamped_limit], row_to_event)?;
        let mut events = Vec::new();
        for row in rows {
            events.push(row??);
        }
        Ok(events)
    }

    /// Persists an [`Artifact`] after redacting secrets from `content`.
    pub fn add_artifact(&mut self, artifact: &Artifact) -> Result<Artifact> {
        let redacted_content = redact_secrets(&artifact.content);
        self.conn.execute(
            "INSERT INTO artifacts (id, run_id, kind, content, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                artifact.id,
                artifact.run_id,
                artifact.kind.as_str(),
                redacted_content,
                artifact.created_at.to_rfc3339(),
            ],
        )?;

        Ok(Artifact {
            content: redacted_content,
            ..artifact.clone()
        })
    }

    /// Lists all artifacts for `run_id` ordered by `created_at ASC`.
    pub fn list_artifacts_for_run(&self, run_id: &str) -> Result<Vec<Artifact>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, run_id, kind, content, created_at
             FROM artifacts
             WHERE run_id = ?1
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![run_id], row_to_artifact)?;
        let mut artifacts = Vec::new();
        for row in rows {
            artifacts.push(row??);
        }
        Ok(artifacts)
    }

    /// Reconstructs a complete run (run metadata, workspace, sessions, ordered events,
    /// and artifacts) from durable SQLite state.
    pub fn reconstruct_run(&self, run_id: &str) -> Result<ReconstructedRun> {
        let run = self
            .get_run(run_id)?
            .ok_or_else(|| StorageError::NotFound(format!("run '{run_id}'")))?;
        let workspace = self.get_workspace_by_id(&run.workspace_id)?;
        let sessions = self.get_sessions_for_run(run_id)?;
        let events = self.list_events_for_run(run_id)?;
        let artifacts = self.list_artifacts_for_run(run_id)?;

        Ok(ReconstructedRun {
            run,
            workspace,
            sessions,
            events,
            artifacts,
        })
    }
}

fn parse_rfc3339(raw: &str, field: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|err| StorageError::InvalidData(format!("invalid timestamp in {field}: {err}")))
}

fn row_to_workspace(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Workspace>> {
    let id: String = row.get(0)?;
    let name: String = row.get(1)?;
    let root_path: String = row.get(2)?;
    let branch: Option<String> = row.get(3)?;
    let herdr_workspace_id: Option<String> = row.get(4)?;
    let created_raw: String = row.get(5)?;
    let updated_raw: String = row.get(6)?;

    Ok((|| {
        Ok(Workspace {
            id,
            name,
            root_path,
            branch,
            herdr_workspace_id,
            created_at: parse_rfc3339(&created_raw, "workspaces.created_at")?,
            updated_at: parse_rfc3339(&updated_raw, "workspaces.updated_at")?,
        })
    })())
}

fn row_to_run(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Run>> {
    let id: String = row.get(0)?;
    let task_id: Option<String> = row.get(1)?;
    let workspace_id: String = row.get(2)?;
    let agent_key: String = row.get(3)?;
    let status_raw: String = row.get(4)?;
    let prompt: String = row.get(5)?;
    let started_raw: String = row.get(6)?;
    let finished_raw: Option<String> = row.get(7)?;
    let error_message: Option<String> = row.get(8)?;

    Ok((|| {
        let status = RunStatus::from_str(&status_raw)?;
        let started_at = parse_rfc3339(&started_raw, "runs.started_at")?;
        let finished_at = finished_raw
            .as_deref()
            .map(|s| parse_rfc3339(s, "runs.finished_at"))
            .transpose()?;
        Ok(Run {
            id,
            task_id,
            workspace_id,
            agent_key,
            status,
            prompt,
            started_at,
            finished_at,
            error_message,
        })
    })())
}

fn row_to_session(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<AgentSession>> {
    let id: String = row.get(0)?;
    let run_id: String = row.get(1)?;
    let agent_key: String = row.get(2)?;
    let pane_id: String = row.get(3)?;
    let session_ref: Option<String> = row.get(4)?;
    let state_raw: String = row.get(5)?;
    let caps_raw: String = row.get(6)?;
    let started_raw: String = row.get(7)?;
    let updated_raw: String = row.get(8)?;

    Ok((|| {
        let capabilities: AgentCapabilities = serde_json::from_str(&caps_raw)?;
        Ok(AgentSession {
            id,
            run_id,
            agent_key,
            pane_id,
            session_ref,
            state: AgentState::parse_normalized(&state_raw),
            capabilities,
            started_at: parse_rfc3339(&started_raw, "agent_sessions.started_at")?,
            updated_at: parse_rfc3339(&updated_raw, "agent_sessions.updated_at")?,
        })
    })())
}

fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Event>> {
    let id: String = row.get(0)?;
    let seq: i64 = row.get(1)?;
    let workspace_id: Option<String> = row.get(2)?;
    let run_id: Option<String> = row.get(3)?;
    let session_id: Option<String> = row.get(4)?;
    let kind: String = row.get(5)?;
    let payload_json: String = row.get(6)?;
    let ts_raw: String = row.get(7)?;

    Ok((|| {
        Ok(Event {
            id,
            seq,
            workspace_id,
            run_id,
            session_id,
            kind,
            payload_json,
            timestamp: parse_rfc3339(&ts_raw, "events.timestamp")?,
        })
    })())
}

fn row_to_artifact(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Artifact>> {
    let id: String = row.get(0)?;
    let run_id: String = row.get(1)?;
    let kind_raw: String = row.get(2)?;
    let content: String = row.get(3)?;
    let created_raw: String = row.get(4)?;

    Ok((|| {
        Ok(Artifact {
            id,
            run_id,
            kind: ArtifactKind::from_str(&kind_raw)?,
            content,
            created_at: parse_rfc3339(&created_raw, "artifacts.created_at")?,
        })
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexagents_domain::resolve_adapter_profile;
    use serde_json::json;

    #[test]
    fn file_backed_storage_uses_wal_mode_and_reconstructs_run() {
        let dir = std::env::temp_dir().join(format!("hexagents-storage-{}", uuid::Uuid::new_v4()));
        let db_path = dir.join("hexagents.db");

        let mut storage = Storage::open(&db_path).expect("open sqlite db");
        let health = storage.health_check().expect("health check");
        assert!(health.ready);
        assert!(health.journal_mode.eq_ignore_ascii_case("wal"));
        assert!(health.foreign_keys);
        assert_eq!(health.schema_version, CURRENT_SCHEMA_VERSION);

        let ws = Workspace::new(
            "HexAgents",
            "/repos/HexAgents",
            Some("main".to_string()),
            Some("herdr-ws-1".to_string()),
        );
        let ws = storage.upsert_workspace(&ws).expect("upsert workspace");

        let run = Run::new(
            &ws.id,
            None,
            "claude",
            "Inspect repo with OPENAI_API_KEY=sk-proj-secret1234567890",
        );
        let stored_run = storage.create_run(&run).expect("create run");
        assert!(!stored_run.prompt.contains("sk-proj-secret1234567890"));

        let profile = resolve_adapter_profile("claude");
        let mut session = AgentSession::new(&stored_run.id, "claude", "p-1", profile.capabilities);
        storage
            .upsert_agent_session(&session)
            .expect("insert session");

        session.state = session.state.transition_to(AgentState::Working).unwrap();
        session.updated_at = Utc::now();
        storage
            .upsert_agent_session(&session)
            .expect("update session");

        let e1 = Event::new(
            Some(ws.id.clone()),
            Some(stored_run.id.clone()),
            Some(session.id.clone()),
            "run.started",
            &json!({"token": "ghp_0123456789abcdef0123456789abcdef0123"}),
        );
        let e1 = storage.append_event(&e1).expect("append event 1");

        let e2 = Event::new(
            Some(ws.id.clone()),
            Some(stored_run.id.clone()),
            Some(session.id.clone()),
            "run.completed",
            &json!({"status": "completed"}),
        );
        let e2 = storage.append_event(&e2).expect("append event 2");
        assert!(e2.seq > e1.seq);

        let art = Artifact::new(
            &stored_run.id,
            ArtifactKind::Log,
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.secret.sig\nAll tests passed",
        );
        storage.add_artifact(&art).expect("add artifact");

        storage
            .update_run_status(&stored_run.id, RunStatus::Completed, Some(Utc::now()), None)
            .expect("complete run");

        let reconstructed = storage
            .reconstruct_run(&stored_run.id)
            .expect("reconstruct run");
        assert_eq!(reconstructed.run.status, RunStatus::Completed);
        assert_eq!(reconstructed.sessions.len(), 1);
        assert_eq!(reconstructed.sessions[0].state, AgentState::Working);
        assert_eq!(reconstructed.events.len(), 2);
        assert!(!reconstructed.events[0].payload_json.contains("ghp_"));
        assert_eq!(reconstructed.artifacts.len(), 1);
        assert!(
            !reconstructed.artifacts[0]
                .content
                .contains("eyJhbGciOiJIUzI1NiJ9")
        );

        drop(storage);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
