use serde::{Deserialize, Serialize};

/// Structured capability report for an agent adapter.
///
/// Capability honesty principle (PRD): HexAgents never reduces adapter support
/// to a single boolean; every adapter declares its exact capabilities.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCapabilities {
    pub interactive_pty: bool,
    pub structured_events: bool,
    pub state_reporting: bool,
    pub session_resume: bool,
    pub approval_detection: bool,
    pub headless_execution: bool,
    pub subagents: bool,
}

/// Registered or fallback adapter profile describing a coding agent integration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterProfile {
    pub agent_key: String,
    pub display_name: String,
    pub command: String,
    pub known: bool,
    pub capabilities: AgentCapabilities,
    pub notes: String,
}

/// Returns the built-in v0.1 adapter capability profiles defined by the PRD.
pub fn builtin_adapter_profiles() -> Vec<AdapterProfile> {
    vec![
        AdapterProfile {
            agent_key: "claude".to_string(),
            display_name: "Claude Code".to_string(),
            command: "claude".to_string(),
            known: true,
            capabilities: AgentCapabilities {
                interactive_pty: true,
                structured_events: true,
                state_reporting: true,
                session_resume: true,
                approval_detection: true,
                headless_execution: true,
                subagents: true,
            },
            notes: "First-class adapter supporting PTY, structured events, resume, and subagents."
                .to_string(),
        },
        AdapterProfile {
            agent_key: "codex".to_string(),
            display_name: "Codex CLI".to_string(),
            command: "codex".to_string(),
            known: true,
            capabilities: AgentCapabilities {
                interactive_pty: true,
                structured_events: true,
                state_reporting: true,
                session_resume: true,
                approval_detection: true,
                headless_execution: true,
                subagents: false,
            },
            notes: "First-class adapter supporting PTY, structured events, and approval detection."
                .to_string(),
        },
        AdapterProfile {
            agent_key: "opencode".to_string(),
            display_name: "OpenCode".to_string(),
            command: "opencode".to_string(),
            known: true,
            capabilities: AgentCapabilities {
                interactive_pty: true,
                structured_events: true,
                state_reporting: true,
                session_resume: true,
                approval_detection: false,
                headless_execution: true,
                subagents: false,
            },
            notes: "First-class adapter supporting PTY, structured events, and session resume."
                .to_string(),
        },
        AdapterProfile {
            agent_key: "cursor".to_string(),
            display_name: "Cursor Agent".to_string(),
            command: "cursor-agent".to_string(),
            known: true,
            capabilities: AgentCapabilities {
                interactive_pty: true,
                structured_events: false,
                state_reporting: true,
                session_resume: false,
                approval_detection: false,
                headless_execution: true,
                subagents: false,
            },
            notes: "First-class PTY adapter with Herdr state observation.".to_string(),
        },
        AdapterProfile {
            agent_key: "generic-cli".to_string(),
            display_name: "Generic CLI".to_string(),
            command: "sh".to_string(),
            known: true,
            capabilities: AgentCapabilities {
                interactive_pty: true,
                structured_events: false,
                state_reporting: false,
                session_resume: false,
                approval_detection: false,
                headless_execution: false,
                subagents: false,
            },
            notes: "Conservative PTY-only fallback for arbitrary CLI tools.".to_string(),
        },
    ]
}

/// Resolves an adapter profile for `agent_key`.
///
/// Unknown agent keys return an honest, conservative fallback profile with `known: false`
/// rather than guessing unsupported capabilities.
pub fn resolve_adapter_profile(agent_key: &str) -> AdapterProfile {
    let normalized = agent_key.trim().to_ascii_lowercase();
    let canonical_key = match normalized.as_str() {
        "claude" | "claude-code" | "claudecode" => "claude",
        "codex" | "codex-cli" => "codex",
        "opencode" | "open-code" => "opencode",
        "cursor" | "cursor-agent" => "cursor",
        "generic" | "generic-cli" => "generic-cli",
        _ => normalized.as_str(),
    };

    if let Some(profile) = builtin_adapter_profiles()
        .into_iter()
        .find(|p| p.agent_key == canonical_key)
    {
        return profile;
    }

    let safe_key = if normalized.is_empty() {
        "unknown".to_string()
    } else {
        normalized
    };

    AdapterProfile {
        agent_key: safe_key.clone(),
        display_name: format!("Unknown ({safe_key})"),
        command: safe_key,
        known: false,
        capabilities: AgentCapabilities {
            interactive_pty: true,
            structured_events: false,
            state_reporting: false,
            session_resume: false,
            approval_detection: false,
            headless_execution: false,
            subagents: false,
        },
        notes: "Unregistered agent; reporting conservative PTY-only capabilities.".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_registry_contains_all_v01_adapters() {
        let profiles = builtin_adapter_profiles();
        let keys: Vec<&str> = profiles.iter().map(|p| p.agent_key.as_str()).collect();
        assert_eq!(
            keys,
            vec!["claude", "codex", "opencode", "cursor", "generic-cli"]
        );
    }

    #[test]
    fn unknown_agent_returns_honest_conservative_capabilities() {
        let profile = resolve_adapter_profile("custom-experimental-agent");
        assert!(!profile.known);
        assert!(profile.capabilities.interactive_pty);
        assert!(!profile.capabilities.structured_events);
        assert!(!profile.capabilities.state_reporting);
        assert!(!profile.capabilities.session_resume);
        assert!(!profile.capabilities.approval_detection);
        assert!(!profile.capabilities.headless_execution);
        assert!(!profile.capabilities.subagents);
    }

    #[test]
    fn resolves_aliases_to_canonical_adapter() {
        let claude = resolve_adapter_profile("Claude-Code");
        assert!(claude.known);
        assert_eq!(claude.agent_key, "claude");
        assert!(claude.capabilities.subagents);
    }
}
