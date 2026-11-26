use std::process::Command;

fn hexagents_bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hexagents"))
}

#[test]
fn cli_help_lists_expected_subcommands() {
    let output = hexagents_bin()
        .arg("--help")
        .output()
        .expect("failed to execute hexagents --help");

    assert!(output.status.success(), "expected exit 0 for --help");
    let stdout = String::from_utf8_lossy(&output.stdout);
    for expected in [
        "doctor", "panes", "agents", "watch", "send", "read", "server", "--socket",
    ] {
        assert!(
            stdout.contains(expected),
            "expected '{expected}' in --help output:\n{stdout}"
        );
    }
}

#[test]
fn cli_version_exits_zero() {
    let output = hexagents_bin()
        .arg("--version")
        .output()
        .expect("failed to execute hexagents --version");

    assert!(output.status.success(), "expected exit 0 for --version");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("hexagents"),
        "expected binary name in --version output: {stdout}"
    );
}

#[test]
fn doctor_json_with_missing_socket_returns_structured_json_without_panicking() {
    let missing_socket = format!("hexagents-cli-missing-{}.sock", std::process::id());
    let output = hexagents_bin()
        .args(["doctor", "--json", "--socket", &missing_socket])
        .output()
        .expect("failed to execute hexagents doctor --json");

    assert!(
        output.status.success(),
        "doctor --json should exit 0 even when server is unreachable; stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let report: serde_json::Value =
        serde_json::from_str(&stdout).expect("doctor --json must emit valid JSON");

    assert_eq!(report["server_reachable"], false);
    assert!(report["ping"].is_null());
    assert_eq!(report["socket_path"], missing_socket);
    assert!(
        report["ping_error"].as_str().is_some_and(|s| !s.is_empty()),
        "expected non-empty ping_error in doctor JSON report: {report}"
    );
}

#[test]
fn panes_and_agents_against_missing_socket_fail_cleanly_with_error_message() {
    let missing_socket = format!("hexagents-cli-missing-cmd-{}.sock", std::process::id());

    for subcmd in ["panes", "agents"] {
        let output = hexagents_bin()
            .args([subcmd, "--socket", &missing_socket])
            .output()
            .expect("failed to execute hexagents subcommand");

        assert!(
            !output.status.success(),
            "expected non-zero exit for '{subcmd}' against missing socket"
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("error:") && stderr.contains(&missing_socket),
            "expected actionable error message referencing socket path, got stderr: {stderr}"
        );
        assert!(
            !stderr.contains("panicked at"),
            "CLI must never panic on missing socket: {stderr}"
        );
    }
}
