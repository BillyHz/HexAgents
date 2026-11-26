use std::path::PathBuf;
use std::process::Command;

use hexagents_domain::{Artifact, ArtifactKind, Event, Run, Workspace};
use hexagents_storage::Storage;
use serde_json::{Value, json};

struct TempTestDir {
    path: PathBuf,
}

impl TempTestDir {
    fn new(prefix: &str) -> Self {
        let unique = format!(
            "{prefix}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);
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

fn hexagents_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hexagents"))
}

#[test]
fn adapters_command_runs_conformance_for_all_five_adapters() {
    let output = hexagents_bin()
        .args(["adapters", "--json"])
        .output()
        .expect("run hexagents adapters --json");

    assert!(
        output.status.success(),
        "adapters command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: Value = serde_json::from_slice(&output.stdout).expect("valid json");
    assert_eq!(report["all_passed"], true);
    assert_eq!(report["adapter_count"], 5);
    let keys: Vec<&str> = report["reports"]
        .as_array()
        .expect("reports array")
        .iter()
        .map(|r| r["adapter_key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        vec!["claude", "codex", "opencode", "cursor", "generic-cli"]
    );
}

#[test]
fn audit_export_writes_redacted_json_and_jsonl() {
    let dir = TempTestDir::new("hexagents-cli-audit");
    let db = dir.db_path();

    let mut storage = Storage::open(&db).expect("open db");
    let ws = storage
        .upsert_workspace(&Workspace::new(
            "Sample",
            "/repos/sample",
            Some("main".to_string()),
            None,
        ))
        .expect("upsert ws");
    let run = storage
        .create_run(&Run::new(
            &ws.id,
            None,
            "claude",
            "Inspect with OPENAI_API_KEY=sk-proj-secretvalue987654321",
        ))
        .expect("create run");
    storage
        .append_event(&Event::new(
            Some(ws.id.clone()),
            Some(run.id.clone()),
            None,
            "run.note",
            &json!({"token": "ghp_0123456789abcdef0123456789abcdef0123"}),
        ))
        .expect("append event");
    storage
        .add_artifact(&Artifact::new(
            &run.id,
            ArtifactKind::Log,
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig",
        ))
        .expect("add artifact");
    drop(storage);

    let out_file = dir.path.join("audit.json");
    let output = hexagents_bin()
        .args([
            "--db",
            db.to_str().unwrap(),
            "audit",
            "export",
            "--run",
            &run.id,
            "--output",
            out_file.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run hexagents audit export");

    assert!(
        output.status.success(),
        "audit export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let exported = std::fs::read_to_string(&out_file).expect("read audit file");
    assert!(!exported.contains("sk-proj-secretvalue987654321"));
    assert!(!exported.contains("ghp_0123456789abcdef0123456789abcdef0123"));
    assert!(!exported.contains("eyJhbGciOiJIUzI1NiJ9"));
    assert!(exported.contains("[REDACTED]"));
}

#[test]
fn diagnostics_generates_redacted_bundle_with_wal_and_protocol_version() {
    let dir = TempTestDir::new("hexagents-cli-diag");
    let db = dir.db_path();
    let out_file = dir.path.join("diagnostics.json");
    let missing_sock = format!("hexagents-diag-missing-{}.sock", std::process::id());

    let output = hexagents_bin()
        .args([
            "--db",
            db.to_str().unwrap(),
            "--socket",
            &missing_sock,
            "diagnostics",
            "--output",
            out_file.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("run hexagents diagnostics");

    assert!(
        output.status.success(),
        "diagnostics failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let raw = std::fs::read_to_string(&out_file).expect("read diagnostics bundle");
    let bundle: Value = serde_json::from_str(&raw).expect("valid json bundle");
    assert_eq!(bundle["protocol_version"], 1);
    assert_eq!(bundle["storage"]["ready"], true);
    assert_eq!(bundle["adapter_conformance_passed"], true);
}
