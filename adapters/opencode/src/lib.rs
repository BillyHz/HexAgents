//! First-class OpenCode (`opencode`) adapter for HexAgents.

use std::collections::BTreeMap;

use hexagents_agent_sdk::{
    AdapterError, AgentAdapter, AuthReadiness, InterruptPlan, InterruptStrategy, LaunchPlan,
    LaunchRequest, LaunchStrategy, ObservedState, ProbeEnvironment, ProbeReport, PromptDelivery,
    PromptEnvelope, RawAgentSignal, normalize_standard_signal, validate_safe_arg,
    validate_session_ref,
};
use hexagents_domain::AgentCapabilities;

const AUTH_ENV_VARS: &[&str] = &[
    "OPENAI_API_KEY",
    "ANTHROPIC_API_KEY",
    "OPENROUTER_API_KEY",
    "OPENCODE_API_KEY",
];

/// First-class adapter for OpenCode (`opencode`).
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenCodeAdapter;

impl OpenCodeAdapter {
    pub const fn new() -> Self {
        Self
    }
}

impl AgentAdapter for OpenCodeAdapter {
    fn key(&self) -> &'static str {
        "opencode"
    }

    fn display_name(&self) -> &'static str {
        "OpenCode"
    }

    fn primary_binary(&self) -> &'static str {
        "opencode"
    }

    fn auth_env_vars(&self) -> &'static [&'static str] {
        AUTH_ENV_VARS
    }

    fn capabilities(&self) -> AgentCapabilities {
        AgentCapabilities {
            interactive_pty: true,
            structured_events: true,
            state_reporting: true,
            session_resume: true,
            approval_detection: false,
            headless_execution: true,
            subagents: false,
        }
    }

    fn probe(&self, env: &ProbeEnvironment) -> Result<ProbeReport, AdapterError> {
        let bin = env.find_binary(self.primary_binary());
        let installed = bin.is_some();
        let has_auth_env = AUTH_ENV_VARS.iter().any(|var| env.has_non_empty_env(var));
        let auth_marker = env.auth_marker(self.key());

        let auth = if has_auth_env || auth_marker == Some(true) {
            AuthReadiness::Authenticated
        } else {
            AuthReadiness::Unauthenticated {
                hint: "Configure a provider via `opencode auth` or export a supported provider API key."
                    .to_string(),
            }
        };

        let mut diagnostics = Vec::new();
        if !installed {
            diagnostics.push("Binary `opencode` was not found on PATH.".to_string());
        }
        if !env.herdr_available() {
            diagnostics
                .push("Herdr runtime is not detected; PTY orchestration unavailable.".to_string());
        }

        Ok(ProbeReport {
            adapter_key: self.key().to_string(),
            display_name: self.display_name().to_string(),
            installed,
            binary_path: bin.map(|b| b.path.display().to_string()),
            version: bin.and_then(|b| b.version.clone()),
            auth,
            capabilities: self.capabilities(),
            diagnostics,
        })
    }

    fn launch(&self, req: LaunchRequest) -> Result<LaunchPlan, AdapterError> {
        for arg in &req.extra_args {
            validate_safe_arg(arg)?;
        }

        let mut args = Vec::new();
        let strategy = if req.headless {
            args.push("run".to_string());
            if let Some(prompt) = &req.initial_prompt {
                args.push(prompt.clone());
            }
            LaunchStrategy::DirectProcess
        } else {
            if let Some(prompt) = &req.initial_prompt {
                args.push("--prompt".to_string());
                args.push(prompt.clone());
            }
            LaunchStrategy::HerdrPty
        };
        args.extend(req.extra_args);

        Ok(LaunchPlan {
            program: self.primary_binary().to_string(),
            args,
            cwd: Some(req.workspace_root),
            env: req.env_overrides,
            strategy,
            uses_shell: false,
        })
    }

    fn resume(&self, session_ref: &str) -> Result<LaunchPlan, AdapterError> {
        let valid_ref = validate_session_ref(session_ref)?;
        Ok(LaunchPlan {
            program: self.primary_binary().to_string(),
            args: vec!["--session".to_string(), valid_ref.to_string()],
            cwd: None,
            env: BTreeMap::new(),
            strategy: LaunchStrategy::HerdrPty,
            uses_shell: false,
        })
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
        normalize_standard_signal(raw_signal, false)
    }

    fn interrupt(&self, session_ref: &str) -> Result<InterruptPlan, AdapterError> {
        let valid_ref = validate_session_ref(session_ref)?;
        Ok(InterruptPlan {
            session_ref: valid_ref.to_string(),
            strategy: InterruptStrategy::CtrlC,
            grace_period_ms: 2_000,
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
    use hexagents_agent_sdk::run_adapter_conformance_suite;

    #[test]
    fn opencode_adapter_passes_conformance_suite() {
        let adapter = OpenCodeAdapter::new();
        let report = run_adapter_conformance_suite(&adapter);
        assert!(
            report.passed,
            "OpenCode conformance failed: {:#?}",
            report.checks
        );
    }
}
