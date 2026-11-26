use hexagents_domain::AgentCapabilities;

use crate::error::AdapterError;
use crate::types::{
    InterruptPlan, LaunchPlan, LaunchRequest, ObservedState, ProbeEnvironment, ProbeReport,
    PromptEnvelope, RawAgentSignal,
};

/// Contract implemented by every HexAgents coding agent adapter.
///
/// Architectural principles:
/// - **Capability honesty:** Every adapter declares exact [`AgentCapabilities`]
///   and returns [`AdapterError::Unsupported`] for unsupported operations.
/// - **Safe execution:** [`AgentAdapter::launch`] and [`AgentAdapter::resume`]
///   return structured argv plans (`uses_shell = false`), never shell strings.
/// - **Human authority:** [`AgentAdapter::observe`] always returns
///   `authorizes_auto_approval = false` and falls back to `AgentState::Unknown`
///   rather than guessing.
pub trait AgentAdapter: Send + Sync {
    /// Canonical lowercase adapter identifier (e.g., `"claude"`, `"codex"`).
    fn key(&self) -> &'static str;

    /// Human-readable adapter display name (e.g., `"Claude Code"`).
    fn display_name(&self) -> &'static str;

    /// Primary executable name expected on `PATH`.
    fn primary_binary(&self) -> &'static str;

    /// Environment variable names that indicate provider auth when non-empty.
    /// Empty slice means the adapter has no provider auth model (e.g., Generic CLI).
    fn auth_env_vars(&self) -> &'static [&'static str];

    /// Structured capability declaration for this adapter.
    fn capabilities(&self) -> AgentCapabilities;

    /// Inspects installation, version, auth readiness, and capabilities in `env`.
    fn probe(&self, env: &ProbeEnvironment) -> Result<ProbeReport, AdapterError>;

    /// Builds a safe, structured launch plan for a new agent session.
    fn launch(&self, req: LaunchRequest) -> Result<LaunchPlan, AdapterError>;

    /// Builds a safe, structured launch plan to resume an existing session.
    ///
    /// Adapters with `capabilities().session_resume == false` MUST return
    /// `Err(AdapterError::Unsupported("session_resume"))`.
    fn resume(&self, session_ref: &str) -> Result<LaunchPlan, AdapterError>;

    /// Builds a safe prompt delivery envelope for an active session.
    fn prompt(&self, session_ref: &str, text: &str) -> Result<PromptEnvelope, AdapterError>;

    /// Normalizes a raw hook/Herdr/terminal signal into an [`ObservedState`].
    fn observe(&self, raw_signal: &RawAgentSignal) -> ObservedState;

    /// Builds an interruption plan for an active session.
    fn interrupt(&self, session_ref: &str) -> Result<InterruptPlan, AdapterError>;

    /// Releases adapter-side resources associated with a session.
    fn release(&self, session_ref: &str) -> Result<(), AdapterError>;
}
