# HexAgents Adapter Compatibility Matrix

HexAgents follows the **Capability Honesty** principle: adapter support is never reduced to a single boolean. Every adapter declares structured `AgentCapabilities`, is verified by the deterministic `hexagents-agent-sdk` conformance suite (`run_adapter_conformance_suite`), and returns `AdapterError::Unsupported` rather than guessing unsupported behavior.

## Version 0.1 Built-in Adapters

Generated from deterministic conformance checks (`hexagents adapters`):

| Adapter | Key | Crate | PTY | Structured Events | State Reporting | Session Resume | Approval Detection | Headless | Subagents | Conformance |
| --- | --- | --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| Claude Code | `claude` | `hexagents-adapter-claude` | Yes | Yes | Yes | Yes (`--resume <id>`) | Yes | Yes (`--print`) | Yes | PASS (9/9) |
| Codex CLI | `codex` | `hexagents-adapter-codex` | Yes | Yes | Yes | Yes (`resume <id>`) | Yes | Yes (`exec`) | No | PASS (9/9) |
| OpenCode | `opencode` | `hexagents-adapter-opencode` | Yes | Yes | Yes | Yes (`--session <id>`) | No | Yes (`run`) | No | PASS (9/9) |
| Cursor Agent | `cursor` | `hexagents-adapter-cursor` | Yes | No | Yes | No (`Unsupported`) | No | Yes (`--print`) | No | PASS (9/9) |
| Generic CLI | `generic-cli` | `hexagents-adapter-generic-cli` | Yes | No | No (`Unknown` only) | No (`Unsupported`) | No | No (`Unsupported`) | No | PASS (9/9) |

## Conformance Checks Verified per Adapter

1. `probe_installed_authenticated`: Detects installed binary, version, and provider auth readiness without reading or copying secrets.
2. `probe_missing_binary`: Reports `installed = false` cleanly when the executable is absent.
3. `probe_unauthenticated`: Reports `Unauthenticated` with actionable setup guidance (or `Unknown` for authless Generic CLI).
4. `launch_safe_argv`: Emits structured argv launch plans (`uses_shell = false`) and rejects shell injection metacharacters (`&&`, `;`, `||`, backticks, `$(...)`).
5. `resume_capability_honesty`: Produces a valid resume plan when `session_resume = true`, or returns `AdapterError::Unsupported("session_resume")` when `false`.
6. `prompt_envelope`: Produces a valid prompt envelope and rejects empty session references.
7. `observe_blocked_state`: Maps blocked signals honestly and enforces `authorizes_auto_approval = false`.
8. `observe_unknown_signal`: Maps unrecognized signals to `AgentState::Unknown` without guessing.
9. `interrupt_and_release`: Produces a safe interruption plan and cleanly releases session references.

## Planned Adapter Backlog (Post-v0.1)

- **Gemini CLI (`gemini`)**: First-class PTY + structured event + session resume adapter.
- **Aider (`aider`)**: Git-aware PTY adapter with explicit diff and commit-gating hooks.
- **Cline / Roo CLI**: Structured event and approval-detection adapter once stable CLI hooks ship.
- **Custom MCP / JSON-RPC Agents**: Generic structured-event adapter for local JSON-RPC agent servers.
