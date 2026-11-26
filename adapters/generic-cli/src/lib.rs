//! Conservative Generic PTY CLI fallback adapter for HexAgents.
//!
//! Capability honesty: declares `structured_events: false`, `state_reporting: false`,
//! `session_resume: false`, and ALWAYS reports `AgentState::Unknown` on observation
//! rather than guessing internal agent state from raw PTY output.

use hexagents_agent_sdk::{
    AdapterError, AgentAdapter, AuthReadiness, InterruptPlan, InterruptStrategy, LaunchPlan,
    LaunchRequest, LaunchStrategy, ObservedState, ProbeEnvironment, ProbeReport, PromptDelivery,
    PromptEnvelope, RawAgentSignal, validate_safe_arg, validate_session_ref,
};
use hexagents_domain::AgentCapabilities;

/// Conservative PTY-only fallback adapter for arbitrary CLI tools.
#[derive(Debug, Clone)]
pub struct GenericCliAdapter {
    program: &'static str,
}

impl Default for GenericCliAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl GenericCliAdapter {
    /// Creates a generic CLI adapter defaulting to `sh`.
    pub const fn new() -> Self {
        Self { program: "sh" }
    }

    /// Creates a generic CLI adapter targeting a specific static binary name.
    pub const fn with_program(program: &'static str) -> Self {
        Self { program }
    }
}

impl AgentAdapter for GenericCliAdapter {
    fn key(&self) -> &'static str {
        "generic-cli"
    }

    fn display_name(&self) -> &'static str {
        "Generic CLI"
    }

    fn primary_binary(&self) -> &'static str {
        self.program
    }

    fn auth_env_vars(&self) -> &'static [&'static str] {
        &[]
    }

    fn capabilities(&self) -> AgentCapabilities {
        AgentCapabilities {
            interactive_pty: true,
            structured_events: false,
            state_reporting: false,
            session_resume: false,
            approval_detection: false,
            headless_execution: false,
            subagents: false,
        }
    }

    fn probe(&self, env: &ProbeEnvironment) -> Result<ProbeReport, AdapterError> {
        let bin = env.find_binary(self.program);
        let installed = bin.is_some();

        let mut diagnostics = Vec::new();
        if !installed {
            diagnostics.push(format!("Binary `{}` was not found on PATH.", self.program));
        }
        diagnostics.push(
            "Generic CLI adapter does not report structured state; observations always return unknown."
                .to_string(),
        );

        Ok(ProbeReport {
            adapter_key: self.key().to_string(),
            display_name: self.display_name().to_string(),
            installed,
            binary_path: bin.map(|b| b.path.display().to_string()),
            version: bin.and_then(|b| b.version.clone()),
            auth: AuthReadiness::Unknown,
            capabilities: self.capabilities(),
            diagnostics,
        })
    }

    fn launch(&self, req: LaunchRequest) -> Result<LaunchPlan, AdapterError> {
        if req.headless {
            return Err(AdapterError::Unsupported("headless_execution"));
        }
        for arg in &req.extra_args {
            validate_safe_arg(arg)?;
        }

        Ok(LaunchPlan {
            program: self.program.to_string(),
            args: req.extra_args,
            cwd: Some(req.workspace_root),
            env: req.env_overrides,
            strategy: LaunchStrategy::HerdrPty,
            uses_shell: false,
        })
    }

    fn resume(&self, _session_ref: &str) -> Result<LaunchPlan, AdapterError> {
        Err(AdapterError::Unsupported("session_resume"))
    }

    fn prompt(&self, session_ref: &str, text: &str) -> Result<PromptEnvelope, AdapterError> {
        let valid_ref = validate_session_ref(session_ref)?;
        if text.trim().is_empty() {
            return Err(AdapterError::InvalidInput(
                "prompt text must not be empty".to_string(),
            ));
        }
        Ok(PromptEnvelope {
            session_ref: valid_ref.to_string(),
            payload: text.to_string(),
            delivery: PromptDelivery::PtyTextWithEnter,
            press_enter: true,
        })
    }

    fn observe(&self, raw_signal: &RawAgentSignal) -> ObservedState {
        let raw_label = raw_signal
            .status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("generic_cli_unobserved");

        ObservedState::unknown(
            raw_label,
            raw_signal.source,
            Some("Generic CLI adapter does not support state reporting.".to_string()),
            raw_signal.observed_at,
        )
    }

    fn interrupt(&self, session_ref: &str) -> Result<InterruptPlan, AdapterError> {
        let valid_ref = validate_session_ref(session_ref)?;
        Ok(InterruptPlan {
            session_ref: valid_ref.to_string(),
            strategy: InterruptStrategy::CtrlC,
            grace_period_ms: 1_500,
        })
    }

    fn release(&self, session_ref: &str) -> Result<(), AdapterError> {
        validate_session_ref(session_ref)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexagents_agent_sdk::{SignalSource, run_adapter_conformance_suite};
    use hexagents_domain::AgentState;

    #[test]
    fn generic_cli_adapter_passes_conformance_suite() {
        let adapter = GenericCliAdapter::new();
        let report = run_adapter_conformance_suite(&adapter);
        assert!(
            report.passed,
            "Generic CLI conformance failed: {:#?}",
            report.checks
        );
    }

    #[test]
    fn generic_cli_always_observes_unknown_state() {
        let adapter = GenericCliAdapter::new();
        let sig = RawAgentSignal::from_status(SignalSource::HerdrStatus, "working");
        let observed = adapter.observe(&sig);
        assert!(matches!(observed.state, AgentState::Unknown(_)));
        assert!(!observed.authorizes_auto_approval);
    }
}
