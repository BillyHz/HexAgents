use std::path::PathBuf;

use hexagents_domain::{AgentCapabilities, AgentState};
use serde::{Deserialize, Serialize};

use crate::adapter::AgentAdapter;
use crate::error::AdapterError;
use crate::types::{AuthReadiness, LaunchRequest, ProbeEnvironment, RawAgentSignal, SignalSource};

/// Single verification result inside a [`ConformanceReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// Complete conformance report produced by [`run_adapter_conformance_suite`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConformanceReport {
    pub adapter_key: String,
    pub display_name: String,
    pub capabilities: AgentCapabilities,
    pub checks: Vec<ConformanceCheck>,
    pub passed: bool,
    pub passed_count: usize,
    pub total_count: usize,
}

/// Runs the deterministic HexAgents adapter conformance test kit against `adapter`.
///
/// Verifies:
/// 1. Installed + authenticated probe behavior.
/// 2. Missing binary probe behavior.
/// 3. Unauthenticated probe behavior (or honest `Unknown` for authless adapters).
/// 4. Safe argv launch plan and shell-injection rejection.
/// 5. Session resume support or honest `AdapterError::Unsupported("session_resume")`.
/// 6. Prompt envelope generation and invalid session rejection.
/// 7. Blocked state observation and Human Authority invariant (`authorizes_auto_approval == false`).
/// 8. Unknown signal observation never guesses a known state.
/// 9. Interrupt and release lifecycle operations.
pub fn run_adapter_conformance_suite(adapter: &dyn AgentAdapter) -> ConformanceReport {
    let caps = adapter.capabilities();
    let binary = adapter.primary_binary();
    let auth_vars = adapter.auth_env_vars();
    let mut checks = Vec::new();

    // 1. Installed & authenticated probe
    let mut installed_env = ProbeEnvironment::new()
        .with_binary(
            binary,
            PathBuf::from(format!("/usr/local/bin/{binary}")),
            Some("1.0.0-test".to_string()),
        )
        .with_herdr(true, Some("0.9.0".to_string()));
    if let Some(first_var) = auth_vars.first() {
        installed_env = installed_env.with_env_var(*first_var, "[PRESENT]");
    }
    match adapter.probe(&installed_env) {
        Ok(report) => {
            let auth_ok = if auth_vars.is_empty() {
                matches!(
                    report.auth,
                    AuthReadiness::Unknown | AuthReadiness::Authenticated
                )
            } else {
                matches!(report.auth, AuthReadiness::Authenticated)
            };
            let ok = report.installed
                && report.version.as_deref() == Some("1.0.0-test")
                && report.capabilities == caps
                && auth_ok;
            checks.push(ConformanceCheck {
                name: "probe_installed_authenticated".to_string(),
                passed: ok,
                detail: format!(
                    "installed={}, version={:?}, auth={:?}",
                    report.installed, report.version, report.auth
                ),
            });
        }
        Err(err) => checks.push(ConformanceCheck {
            name: "probe_installed_authenticated".to_string(),
            passed: false,
            detail: format!("probe failed: {err}"),
        }),
    }

    // 2. Missing binary probe
    let missing_env = ProbeEnvironment::new();
    match adapter.probe(&missing_env) {
        Ok(report) => {
            let ok = !report.installed && report.binary_path.is_none();
            checks.push(ConformanceCheck {
                name: "probe_missing_binary".to_string(),
                passed: ok,
                detail: format!(
                    "installed={}, path={:?}",
                    report.installed, report.binary_path
                ),
            });
        }
        Err(err) => checks.push(ConformanceCheck {
            name: "probe_missing_binary".to_string(),
            passed: false,
            detail: format!("unexpected probe error: {err}"),
        }),
    }

    // 3. Unauthenticated probe
    let unauth_env = ProbeEnvironment::new()
        .with_binary(
            binary,
            PathBuf::from(format!("/usr/local/bin/{binary}")),
            Some("1.0.0-test".to_string()),
        )
        .with_herdr(true, Some("0.9.0".to_string()));
    match adapter.probe(&unauth_env) {
        Ok(report) => {
            let auth_ok = if auth_vars.is_empty() {
                matches!(report.auth, AuthReadiness::Unknown)
            } else {
                matches!(report.auth, AuthReadiness::Unauthenticated { .. })
            };
            let ok = report.installed && auth_ok;
            checks.push(ConformanceCheck {
                name: "probe_unauthenticated".to_string(),
                passed: ok,
                detail: format!("installed={}, auth={:?}", report.installed, report.auth),
            });
        }
        Err(err) => checks.push(ConformanceCheck {
            name: "probe_unauthenticated".to_string(),
            passed: false,
            detail: format!("unexpected probe error: {err}"),
        }),
    }

    // 4. Safe launch plan + shell injection rejection
    let valid_req = LaunchRequest::new(PathBuf::from("/workspace/project"));
    let mut unsafe_req = LaunchRequest::new(PathBuf::from("/workspace/project"));
    unsafe_req.extra_args.push("ok && rm -rf /".to_string());

    let launch_valid_ok = match adapter.launch(valid_req) {
        Ok(plan) => !plan.uses_shell && !plan.program.trim().is_empty(),
        Err(_) => false,
    };
    let launch_rejects_injection = matches!(
        adapter.launch(unsafe_req),
        Err(AdapterError::UnsafeArgument(_))
    );
    checks.push(ConformanceCheck {
        name: "launch_safe_argv".to_string(),
        passed: launch_valid_ok && launch_rejects_injection,
        detail: format!(
            "valid_launch={launch_valid_ok}, rejects_shell_injection={launch_rejects_injection}"
        ),
    });

    // 5. Resume capability honesty
    let resume_res = adapter.resume("sess-conformance-123");
    let (resume_ok, resume_detail) = if caps.session_resume {
        match resume_res {
            Ok(plan) => {
                let has_ref = plan.args.iter().any(|a| a.contains("sess-conformance-123"));
                let ok = !plan.uses_shell && has_ref;
                (
                    ok,
                    format!("supported: program={}, args={:?}", plan.program, plan.args),
                )
            }
            Err(err) => (
                false,
                format!("declared session_resume=true but failed: {err}"),
            ),
        }
    } else {
        match resume_res {
            Err(AdapterError::Unsupported("session_resume")) => (
                true,
                "honestly returned Unsupported(\"session_resume\")".to_string(),
            ),
            other => (
                false,
                format!("expected Unsupported(\"session_resume\"), got {other:?}"),
            ),
        }
    };
    checks.push(ConformanceCheck {
        name: "resume_capability_honesty".to_string(),
        passed: resume_ok,
        detail: resume_detail,
    });

    // 6. Prompt envelope
    let prompt_ok = match adapter.prompt("sess-conformance-123", "Summarize changes") {
        Ok(env) => env.session_ref == "sess-conformance-123" && !env.payload.is_empty(),
        Err(_) => false,
    };
    let empty_session_rejected = adapter.prompt("", "Summarize changes").is_err();
    checks.push(ConformanceCheck {
        name: "prompt_envelope".to_string(),
        passed: prompt_ok && empty_session_rejected,
        detail: format!("valid_prompt={prompt_ok}, rejects_empty_session={empty_session_rejected}"),
    });

    // 7. Observe blocked state + Human Authority invariant
    let mut blocked_sig = RawAgentSignal::from_status(SignalSource::HerdrStatus, "blocked");
    blocked_sig.approval_prompt = Some("Allow running git push?".to_string());
    let observed_blocked = adapter.observe(&blocked_sig);
    let blocked_state_ok = if caps.state_reporting {
        observed_blocked.state == AgentState::Blocked
    } else {
        matches!(observed_blocked.state, AgentState::Unknown(_))
    };
    let human_authority_ok = !observed_blocked.authorizes_auto_approval;
    checks.push(ConformanceCheck {
        name: "observe_blocked_state".to_string(),
        passed: blocked_state_ok && human_authority_ok,
        detail: format!(
            "state={}, authorizes_auto_approval={}",
            observed_blocked.state, observed_blocked.authorizes_auto_approval
        ),
    });

    // 8. Observe unknown signal never guesses
    let unknown_sig =
        RawAgentSignal::from_status(SignalSource::TerminalHint, "unrecognized_signal_v99");
    let observed_unknown = adapter.observe(&unknown_sig);
    let unknown_ok = matches!(observed_unknown.state, AgentState::Unknown(_))
        && !observed_unknown.authorizes_auto_approval;
    checks.push(ConformanceCheck {
        name: "observe_unknown_signal".to_string(),
        passed: unknown_ok,
        detail: format!(
            "state={}, authorizes_auto_approval={}",
            observed_unknown.state, observed_unknown.authorizes_auto_approval
        ),
    });

    // 9. Interrupt and release
    let interrupt_ok = adapter
        .interrupt("sess-conformance-123")
        .map(|p| p.session_ref == "sess-conformance-123")
        .unwrap_or(false);
    let release_ok = adapter.release("sess-conformance-123").is_ok();
    checks.push(ConformanceCheck {
        name: "interrupt_and_release".to_string(),
        passed: interrupt_ok && release_ok,
        detail: format!("interrupt={interrupt_ok}, release={release_ok}"),
    });

    let total_count = checks.len();
    let passed_count = checks.iter().filter(|c| c.passed).count();
    let passed = passed_count == total_count;

    ConformanceReport {
        adapter_key: adapter.key().to_string(),
        display_name: adapter.display_name().to_string(),
        capabilities: caps,
        checks,
        passed,
        passed_count,
        total_count,
    }
}

/// Renders a Markdown compatibility matrix table from conformance reports.
pub fn render_compatibility_matrix(reports: &[ConformanceReport]) -> String {
    let mut out = String::new();
    out.push_str("| Adapter | Key | PTY | Structured Events | State Reporting | Session Resume | Approval Detection | Headless | Subagents | Conformance |\n");
    out.push_str("| --- | --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |\n");

    let mark = |flag: bool| if flag { "Yes" } else { "No" };

    for report in reports {
        let c = &report.capabilities;
        let status = if report.passed { "PASS" } else { "FAIL" };
        out.push_str(&format!(
            "| {} | `{}` | {} | {} | {} | {} | {} | {} | {} | {} ({}/{}) |\n",
            report.display_name,
            report.adapter_key,
            mark(c.interactive_pty),
            mark(c.structured_events),
            mark(c.state_reporting),
            mark(c.session_resume),
            mark(c.approval_detection),
            mark(c.headless_execution),
            mark(c.subagents),
            status,
            report.passed_count,
            report.total_count,
        ));
    }

    out
}
