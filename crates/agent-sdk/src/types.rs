use std::collections::BTreeMap;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use hexagents_domain::{AgentCapabilities, AgentState};
use serde::{Deserialize, Serialize};

use crate::error::AdapterError;

/// Metadata for a binary detected in a [`ProbeEnvironment`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeBinaryInfo {
    pub path: PathBuf,
    pub version: Option<String>,
}

/// Injectable environment passed to [`crate::AgentAdapter::probe`].
///
/// Using an explicit environment allows deterministic unit and conformance tests
/// without touching live host installations or provider credentials.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProbeEnvironment {
    binaries: BTreeMap<String, ProbeBinaryInfo>,
    env_vars: BTreeMap<String, String>,
    auth_markers: BTreeMap<String, bool>,
    herdr_available: bool,
    herdr_version: Option<String>,
}

impl ProbeEnvironment {
    /// Creates an empty probe environment (no binaries, no auth, no Herdr).
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a discovered binary and optional version string.
    pub fn with_binary(
        mut self,
        name: impl Into<String>,
        path: impl Into<PathBuf>,
        version: Option<String>,
    ) -> Self {
        self.binaries.insert(
            name.into(),
            ProbeBinaryInfo {
                path: path.into(),
                version,
            },
        );
        self
    }

    /// Registers an environment variable for non-secret presence checks.
    ///
    /// Security invariant: adapters must only check presence/non-emptiness and
    /// must NEVER copy or echo credential values into reports or storage.
    pub fn with_env_var(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env_vars.insert(key.into(), value.into());
        self
    }

    /// Registers an explicit provider CLI auth readiness marker (for example,
    /// an OAuth session file managed by the provider CLI itself).
    pub fn with_auth_marker(mut self, adapter_key: impl Into<String>, authenticated: bool) -> Self {
        self.auth_markers.insert(adapter_key.into(), authenticated);
        self
    }

    /// Marks Herdr runtime availability in this probe environment.
    pub fn with_herdr(mut self, available: bool, version: Option<String>) -> Self {
        self.herdr_available = available;
        self.herdr_version = version;
        self
    }

    /// Looks up a binary by name.
    pub fn find_binary(&self, name: &str) -> Option<&ProbeBinaryInfo> {
        self.binaries.get(name)
    }

    /// Returns `true` if the named environment variable is present and non-empty.
    pub fn has_non_empty_env(&self, key: &str) -> bool {
        self.env_vars
            .get(key)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false)
    }

    /// Returns the explicit provider auth marker for `adapter_key`, if known.
    pub fn auth_marker(&self, adapter_key: &str) -> Option<bool> {
        self.auth_markers.get(adapter_key).copied()
    }

    /// Returns whether Herdr runtime is available in this environment.
    pub fn herdr_available(&self) -> bool {
        self.herdr_available
    }

    /// Returns the detected Herdr version, if available.
    pub fn herdr_version(&self) -> Option<&str> {
        self.herdr_version.as_deref()
    }

    /// Inspects the current host `PATH` and non-secret env var presence for a list
    /// of binary names and auth env var names. Never copies secret values.
    pub fn from_host(binary_names: &[&str], auth_var_names: &[&str]) -> Self {
        let mut env = Self::new();
        for &bin in binary_names {
            if let Some(path) = find_on_path(bin) {
                env = env.with_binary(bin, path, None);
            }
        }
        for &var in auth_var_names {
            if let Ok(val) = std::env::var(var)
                && !val.trim().is_empty()
            {
                // Store only a redacted sentinel so secret values never enter memory structures.
                env = env.with_env_var(var, "[PRESENT]");
            }
        }
        if let Some(herdr_path) = find_on_path("herdr") {
            env = env
                .with_binary("herdr", herdr_path, None)
                .with_herdr(true, None);
        }
        env
    }
}

fn find_on_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let direct = dir.join(binary);
        if direct.is_file() {
            return Some(direct);
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{binary}.{ext}"));
                if with_ext.is_file() {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

/// Provider authentication readiness observed during [`crate::AgentAdapter::probe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AuthReadiness {
    Authenticated,
    Unauthenticated { hint: String },
    Unknown,
}

/// Structured output returned by [`crate::AgentAdapter::probe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeReport {
    pub adapter_key: String,
    pub display_name: String,
    pub installed: bool,
    pub binary_path: Option<String>,
    pub version: Option<String>,
    pub auth: AuthReadiness,
    pub capabilities: AgentCapabilities,
    pub diagnostics: Vec<String>,
}

/// Execution strategy chosen by an adapter when launching or resuming a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaunchStrategy {
    HerdrPty,
    DirectProcess,
}

/// Structured launch request passed to [`crate::AgentAdapter::launch`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchRequest {
    pub workspace_root: PathBuf,
    pub initial_prompt: Option<String>,
    pub extra_args: Vec<String>,
    pub env_overrides: BTreeMap<String, String>,
    pub headless: bool,
}

impl LaunchRequest {
    /// Creates a default interactive launch request for `workspace_root`.
    pub fn new(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: workspace_root.into(),
            initial_prompt: None,
            extra_args: Vec::new(),
            env_overrides: BTreeMap::new(),
            headless: false,
        }
    }
}

/// Safe, structured process launch plan produced by an adapter.
///
/// Architectural boundary: adapters NEVER return raw shell strings for execution;
/// `uses_shell` is always `false` and arguments are represented as an explicit argv vector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchPlan {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub strategy: LaunchStrategy,
    pub uses_shell: bool,
}

/// Mechanism used to deliver a prompt to an active session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PromptDelivery {
    PtyTextWithEnter,
    StructuredStdin,
}

/// Safe prompt delivery envelope produced by [`crate::AgentAdapter::prompt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptEnvelope {
    pub session_ref: String,
    pub payload: String,
    pub delivery: PromptDelivery,
    pub press_enter: bool,
}

/// Origin of a raw signal fed to [`crate::AgentAdapter::observe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalSource {
    NativeHook,
    HerdrStatus,
    TerminalHint,
    ProcessExit,
    Unknown,
}

/// Confidence level associated with a normalized [`ObservedState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationConfidence {
    High,
    Medium,
    Low,
    None,
}

/// Raw runtime observation signal passed into [`crate::AgentAdapter::observe`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawAgentSignal {
    pub source: SignalSource,
    pub status: Option<String>,
    pub detail: Option<String>,
    pub exit_code: Option<i32>,
    pub approval_prompt: Option<String>,
    pub observed_at: DateTime<Utc>,
}

impl RawAgentSignal {
    /// Creates a raw signal with a status string from `source`.
    pub fn from_status(source: SignalSource, status: impl Into<String>) -> Self {
        Self {
            source,
            status: Some(status.into()),
            detail: None,
            exit_code: None,
            approval_prompt: None,
            observed_at: Utc::now(),
        }
    }
}

/// Normalized state returned by [`crate::AgentAdapter::observe`].
///
/// Human Authority invariant: `authorizes_auto_approval` is ALWAYS `false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservedState {
    pub state: AgentState,
    pub source: SignalSource,
    pub confidence: ObservationConfidence,
    pub reason: Option<String>,
    pub approval_requested: bool,
    pub authorizes_auto_approval: bool,
    pub observed_at: DateTime<Utc>,
}

impl ObservedState {
    /// Constructs a normalized observation while enforcing `authorizes_auto_approval = false`.
    pub fn new(
        state: AgentState,
        source: SignalSource,
        confidence: ObservationConfidence,
        reason: Option<String>,
        approval_requested: bool,
        observed_at: DateTime<Utc>,
    ) -> Self {
        let auto_approval = state.authorizes_auto_approval();
        debug_assert!(!auto_approval);
        Self {
            state,
            source,
            confidence,
            reason,
            approval_requested,
            authorizes_auto_approval: false,
            observed_at,
        }
    }

    /// Constructs an honest `AgentState::Unknown` observation.
    pub fn unknown(
        raw_label: impl Into<String>,
        source: SignalSource,
        reason: Option<String>,
        observed_at: DateTime<Utc>,
    ) -> Self {
        Self::new(
            AgentState::Unknown(raw_label.into()),
            source,
            ObservationConfidence::None,
            reason,
            false,
            observed_at,
        )
    }
}

/// Strategy used to interrupt an active agent session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InterruptStrategy {
    CtrlC,
    SigInt,
    HerdrCancel,
}

/// Structured plan returned by [`crate::AgentAdapter::interrupt`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterruptPlan {
    pub session_ref: String,
    pub strategy: InterruptStrategy,
    pub grace_period_ms: u64,
}

/// Rejects NUL bytes, line breaks, and shell command-chaining metacharacters in
/// structured CLI arguments passed to an adapter.
pub fn validate_safe_arg(arg: &str) -> Result<(), AdapterError> {
    if arg.contains('\0') || arg.contains('\n') || arg.contains('\r') {
        return Err(AdapterError::UnsafeArgument(
            "argument contains control characters".to_string(),
        ));
    }
    for forbidden in [";", "&&", "||", "`", "$(", "|"] {
        if arg.contains(forbidden) {
            return Err(AdapterError::UnsafeArgument(format!(
                "argument contains forbidden shell metacharacter '{forbidden}'"
            )));
        }
    }
    Ok(())
}

/// Validates a session reference identifier before passing it to CLI flags or Herdr.
pub fn validate_session_ref(session_ref: &str) -> Result<&str, AdapterError> {
    let trimmed = session_ref.trim();
    if trimmed.is_empty() {
        return Err(AdapterError::InvalidInput(
            "session_ref must not be empty".to_string(),
        ));
    }
    if trimmed.starts_with('-') {
        return Err(AdapterError::UnsafeArgument(
            "session_ref must not start with '-'".to_string(),
        ));
    }
    validate_safe_arg(trimmed)?;
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
    {
        return Err(AdapterError::UnsafeArgument(format!(
            "session_ref '{trimmed}' contains disallowed characters"
        )));
    }
    Ok(trimmed)
}

/// Shared helper to normalize standard native-hook and Herdr signals into [`ObservedState`].
///
/// Falls back to [`AgentState::Unknown`] for any unrecognized or absent status
/// rather than guessing.
pub fn normalize_standard_signal(
    raw_signal: &RawAgentSignal,
    supports_approval_detection: bool,
) -> ObservedState {
    let confidence = match raw_signal.source {
        SignalSource::NativeHook => ObservationConfidence::High,
        SignalSource::HerdrStatus | SignalSource::ProcessExit => ObservationConfidence::Medium,
        SignalSource::TerminalHint => ObservationConfidence::Low,
        SignalSource::Unknown => ObservationConfidence::None,
    };

    let approval_requested = supports_approval_detection
        && raw_signal
            .approval_prompt
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty());

    if let Some(exit_code) = raw_signal.exit_code {
        let state = if exit_code == 0 {
            AgentState::Completed
        } else {
            AgentState::Failed
        };
        return ObservedState::new(
            state,
            raw_signal.source,
            confidence,
            raw_signal
                .detail
                .clone()
                .or_else(|| Some(format!("process exited with code {exit_code}"))),
            false,
            raw_signal.observed_at,
        );
    }

    let Some(status_raw) = raw_signal
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return ObservedState::unknown(
            "missing_status",
            raw_signal.source,
            raw_signal.detail.clone(),
            raw_signal.observed_at,
        );
    };

    let normalized = match status_raw.to_ascii_lowercase().as_str() {
        "waiting_for_approval" | "needs_approval" | "awaiting_input" | "blocked" => {
            AgentState::Blocked
        }
        "running" | "busy" | "thinking" | "working" => AgentState::Working,
        "ready" | "waiting" | "idle" => AgentState::Idle,
        "finished" | "success" | "done" | "completed" => AgentState::Completed,
        "error" | "crashed" | "failed" => AgentState::Failed,
        "aborted" | "interrupted" | "cancelled" | "canceled" => AgentState::Cancelled,
        "starting" | "booting" => AgentState::Starting,
        "discovered" => AgentState::Discovered,
        _ => AgentState::Unknown(status_raw.to_string()),
    };

    if matches!(normalized, AgentState::Unknown(_)) {
        return ObservedState::unknown(
            status_raw,
            raw_signal.source,
            raw_signal
                .detail
                .clone()
                .or_else(|| Some(format!("unrecognized signal status '{status_raw}'"))),
            raw_signal.observed_at,
        );
    }

    ObservedState::new(
        normalized,
        raw_signal.source,
        confidence,
        raw_signal
            .detail
            .clone()
            .or_else(|| raw_signal.approval_prompt.clone()),
        approval_requested,
        raw_signal.observed_at,
    )
}
