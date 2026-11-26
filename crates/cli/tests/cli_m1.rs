use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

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
        std::fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn db_path(&self) -> PathBuf {
        self.path.join("hexagents.db")
    }

    fn workspace_dir(&self) -> PathBuf {
        let ws = self.path.join("sample-repo");
        std::fs::create_dir_all(&ws).expect("create sample workspace dir");
        ws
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

fn missing_socket_name(tag: &str) -> String {
    format!("hexagents-m1-missing-{tag}-{}.sock", std::process::id())
}

#[test]
fn doctor_json_reports_sqlite_wal_storage_ready() {
    let dir = TempTestDir::new("hexagents-cli-doctor");
    let db = dir.db_path();
    let socket = missing_socket_name("doctor");

    let output = hexagents_bin()
        .args([
            "--db",
            db.to_str().unwrap(),
            "--socket",
            &socket,
            "doctor",
            "--json",
        ])
        .output()
        .expect("execute hexagents doctor --json");

    assert!(
        output.status.success(),
        "expected exit 0, stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: Value =
        serde_json::from_slice(&output.stdout).expect("doctor --json must emit valid JSON");
    assert_eq!(report["server_reachable"], false);
    assert_eq!(report["storage"]["ready"], true);
    assert!(
        report["storage"]["journal_mode"]
            .as_str()
            .is_some_and(|m| m.eq_ignore_ascii_case("wal")),
        "expected WAL journal_mode, got {}",
        report["storage"]["journal_mode"]
    );
    assert_eq!(report["storage"]["foreign_keys"], true);
    assert!(
        report["storage"]["schema_version"]
            .as_i64()
            .is_some_and(|v| v >= 1)
    );
}

#[test]
fn workspace_open_and_list_persist_workspace_and_event() {
    let dir = TempTestDir::new("hexagents-cli-ws");
    let db = dir.db_path();
    let ws_dir = dir.workspace_dir();
    let socket = missing_socket_name("ws");

    let open_out = hexagents_bin()
        .args([
            "--db",
            db.to_str().unwrap(),
            "--socket",
            &socket,
            "workspace",
            "open",
            ws_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .expect("execute hexagents workspace open --json");

    assert!(
        open_out.status.success(),
        "workspace open failed: {}",
        String::from_utf8_lossy(&open_out.stderr)
    );

    let opened: Value =
        serde_json::from_slice(&open_out.stdout).expect("workspace open must emit valid JSON");
    let ws_id = opened["workspace"]["id"]
        .as_str()
        .expect("workspace.id string");
    assert!(ws_id.starts_with("ws-"));
    assert_eq!(opened["workspace"]["name"], "sample-repo");
    assert!(opened["event_id"].as_str().is_some());
    assert!(opened["event_seq"].as_i64().is_some_and(|s| s >= 1));

    let list_out = hexagents_bin()
        .args(["--db", db.to_str().unwrap(), "workspace", "list", "--json"])
        .output()
        .expect("execute hexagents workspace list --json");

    assert!(
        list_out.status.success(),
        "workspace list failed: {}",
        String::from_utf8_lossy(&list_out.stderr)
    );

    let list: Value =
        serde_json::from_slice(&list_out.stdout).expect("workspace list must emit valid JSON");
    let workspaces = list.as_array().expect("workspace list must be JSON array");
    assert_eq!(workspaces.len(), 1);
    assert_eq!(workspaces[0]["id"], ws_id);
    assert_eq!(workspaces[0]["name"], "sample-repo");
}

#[test]
fn agent_list_json_reports_structured_seven_field_capabilities() {
    let dir = TempTestDir::new("hexagents-cli-agents");
    let db = dir.db_path();
    let socket = missing_socket_name("agents");

    let output = hexagents_bin()
        .args([
            "--db",
            db.to_str().unwrap(),
            "--socket",
            &socket,
            "agent",
            "list",
            "--json",
        ])
        .output()
        .expect("execute hexagents agent list --json");

    assert!(
        output.status.success(),
        "agent list --json failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let report: Value =
        serde_json::from_slice(&output.stdout).expect("agent list must emit valid JSON");
    assert_eq!(report["herdr_reachable"], false);

    let adapters = report["adapters"]
        .as_array()
        .expect("adapters must be an array");
    let keys: Vec<&str> = adapters
        .iter()
        .filter_map(|a| a["agent_key"].as_str())
        .collect();
    assert_eq!(
        keys,
        vec!["claude", "codex", "opencode", "cursor", "generic-cli"]
    );

    let expected_cap_fields = [
        "interactive_pty",
        "structured_events",
        "state_reporting",
        "session_resume",
        "approval_detection",
        "headless_execution",
        "subagents",
    ];

    for adapter in adapters {
        let caps = adapter["capabilities"]
            .as_object()
            .expect("capabilities must be a structured object, never a single boolean");
        assert_eq!(
            caps.len(),
            expected_cap_fields.len(),
            "expected exactly 7 capability fields for {}",
            adapter["agent_key"]
        );
        for field in expected_cap_fields {
            assert!(
                caps.get(field).is_some_and(Value::is_boolean),
                "capability '{field}' must be a boolean for {}",
                adapter["agent_key"]
            );
        }
    }
}

#[test]
fn run_against_missing_socket_fails_cleanly_persists_redacted_prompt_and_events() {
    let dir = TempTestDir::new("hexagents-cli-run");
    let db = dir.db_path();
    let ws_dir = dir.workspace_dir();
    let socket = missing_socket_name("run");
    let synthetic_secret = "ghp_syntheticToken12345678901234567890";
    let prompt = format!("test {synthetic_secret}");

    let run_out = hexagents_bin()
        .args([
            "--db",
            db.to_str().unwrap(),
            "--socket",
            &socket,
            "run",
            "--agent",
            "claude",
            "--workspace",
            ws_dir.to_str().unwrap(),
            "--prompt",
            &prompt,
            "--json",
        ])
        .output()
        .expect("execute hexagents run");

    assert!(
        !run_out.status.success(),
        "run against missing socket must exit non-zero"
    );
    let stderr = String::from_utf8_lossy(&run_out.stderr);
    assert!(
        stderr.contains("error:"),
        "expected structured error message on stderr, got: {stderr}"
    );
    assert!(
        !stderr.contains("panicked at"),
        "CLI must never panic on unreachable socket: {stderr}"
    );

    // Inspect persisted runs via `hexagents runs --json`.
    let runs_out = hexagents_bin()
        .args(["--db", db.to_str().unwrap(), "runs", "--json"])
        .output()
        .expect("execute hexagents runs --json");
    assert!(
        runs_out.status.success(),
        "runs --json failed: {}",
        String::from_utf8_lossy(&runs_out.stderr)
    );

    let runs: Value = serde_json::from_slice(&runs_out.stdout).expect("runs --json valid JSON");
    let runs_arr = runs.as_array().expect("runs must be an array");
    assert_eq!(runs_arr.len(), 1);

    let run_id = runs_arr[0]["id"].as_str().expect("run id");
    assert_eq!(runs_arr[0]["status"], "failed");
    assert_eq!(runs_arr[0]["agent_key"], "claude");
    let persisted_prompt = runs_arr[0]["prompt"].as_str().expect("run prompt");
    assert!(
        !persisted_prompt.contains(synthetic_secret),
        "raw secret leaked in persisted run prompt: {persisted_prompt}"
    );
    assert!(
        persisted_prompt.contains("[REDACTED]"),
        "expected [REDACTED] placeholder in persisted prompt: {persisted_prompt}"
    );

    // Inspect full reconstructed run via `hexagents run-show <id> --json`.
    let show_out = hexagents_bin()
        .args(["--db", db.to_str().unwrap(), "run-show", run_id, "--json"])
        .output()
        .expect("execute hexagents run-show --json");
    assert!(
        show_out.status.success(),
        "run-show --json failed: {}",
        String::from_utf8_lossy(&show_out.stderr)
    );

    let show_stdout = String::from_utf8_lossy(&show_out.stdout);
    assert!(
        !show_stdout.contains(synthetic_secret),
        "raw secret leaked in run-show output"
    );

    let reconstructed: Value =
        serde_json::from_str(&show_stdout).expect("run-show must emit valid JSON");
    assert_eq!(reconstructed["run"]["id"], run_id);
    assert_eq!(reconstructed["run"]["status"], "failed");

    let events = reconstructed["events"]
        .as_array()
        .expect("reconstructed events array");
    let event_kinds: Vec<&str> = events.iter().filter_map(|e| e["kind"].as_str()).collect();
    assert_eq!(event_kinds, vec!["run.started", "run.failed"]);

    let seq0 = events[0]["seq"].as_i64().expect("event 0 seq");
    let seq1 = events[1]["seq"].as_i64().expect("event 1 seq");
    assert!(seq1 > seq0, "event sequences must be strictly increasing");
}
