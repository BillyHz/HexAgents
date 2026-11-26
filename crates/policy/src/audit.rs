use chrono::{DateTime, Utc};
use hexagents_domain::{
    AgentSession, Artifact, Event, Run, Workspace, redact_json_string, redact_secrets,
};
use hexagents_storage::{CURRENT_SCHEMA_VERSION, ReconstructedRun, Storage};
use serde::Serialize;

use crate::error::PolicyError;

/// Output serialization format for audit log exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditFormat {
    Json,
    Jsonl,
}

/// Redacted audit export bundle reconstructed from SQLite durable state.
#[derive(Debug, Clone, Serialize)]
pub struct AuditExport {
    pub exported_at: DateTime<Utc>,
    pub schema_version: i64,
    pub run_filter: Option<String>,
    pub runs: Vec<ReconstructedRun>,
}

/// Exports runs, sessions, events, and artifacts from `storage`, passing every
/// text and JSON field through [`redact_secrets`] / [`redact_json_string`] as
/// defense-in-depth before leaving HexAgents.
pub fn export_audit_log(
    storage: &Storage,
    run_id: Option<&str>,
    limit: usize,
) -> Result<AuditExport, PolicyError> {
    let mut reconstructed = Vec::new();

    if let Some(id) = run_id {
        let run = storage.reconstruct_run(id)?;
        reconstructed.push(redact_reconstructed_run(run));
    } else {
        let runs = storage.list_runs(limit)?;
        for run in runs {
            let full = storage.reconstruct_run(&run.id)?;
            reconstructed.push(redact_reconstructed_run(full));
        }
    }

    Ok(AuditExport {
        exported_at: Utc::now(),
        schema_version: CURRENT_SCHEMA_VERSION,
        run_filter: run_id.map(str::to_string),
        runs: reconstructed,
    })
}

/// Renders an [`AuditExport`] as pretty JSON or newline-delimited JSON (JSONL).
pub fn render_audit_log(export: &AuditExport, format: AuditFormat) -> Result<String, PolicyError> {
    match format {
        AuditFormat::Json => Ok(serde_json::to_string_pretty(export)?),
        AuditFormat::Jsonl => {
            let mut lines = Vec::new();
            for run in &export.runs {
                lines.push(serde_json::to_string(&serde_json::json!({
                    "record_type": "run",
                    "exported_at": export.exported_at,
                    "run": run.run,
                    "workspace": run.workspace,
                }))?);
                for session in &run.sessions {
                    lines.push(serde_json::to_string(&serde_json::json!({
                        "record_type": "session",
                        "run_id": run.run.id,
                        "session": session,
                    }))?);
                }
                for event in &run.events {
                    lines.push(serde_json::to_string(&serde_json::json!({
                        "record_type": "event",
                        "run_id": run.run.id,
                        "event": event,
                    }))?);
                }
                for artifact in &run.artifacts {
                    lines.push(serde_json::to_string(&serde_json::json!({
                        "record_type": "artifact",
                        "run_id": run.run.id,
                        "artifact": artifact,
                    }))?);
                }
            }
            Ok(lines.join("\n"))
        }
    }
}

fn redact_reconstructed_run(entry: ReconstructedRun) -> ReconstructedRun {
    ReconstructedRun {
        run: Run {
            prompt: redact_secrets(&entry.run.prompt),
            error_message: entry.run.error_message.as_deref().map(redact_secrets),
            ..entry.run
        },
        workspace: entry.workspace.map(|ws| Workspace {
            name: redact_secrets(&ws.name),
            root_path: redact_secrets(&ws.root_path),
            branch: ws.branch.as_deref().map(redact_secrets),
            ..ws
        }),
        sessions: entry
            .sessions
            .into_iter()
            .map(|s| AgentSession {
                session_ref: s.session_ref.as_deref().map(redact_secrets),
                ..s
            })
            .collect(),
        events: entry
            .events
            .into_iter()
            .map(|e| Event {
                payload_json: redact_json_string(&e.payload_json),
                ..e
            })
            .collect(),
        artifacts: entry
            .artifacts
            .into_iter()
            .map(|a| Artifact {
                content: redact_secrets(&a.content),
                ..a
            })
            .collect(),
    }
}
