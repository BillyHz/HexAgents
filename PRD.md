# PRD — HexAgents

## Vision
HexAgents is a local-first desktop and CLI orchestration platform for running multiple coding agents safely, visibly, and in parallel. Version 0.1 reuses Herdr as the terminal runtime, then layers task orchestration, isolated Git worktrees, capability-aware agent adapters, approvals, memory, and auditability.

## Target User Outcomes
A developer using HexAgents can:
- Open a repository as a workspace.
- Describe an objective to a coordinator and inspect/approve the proposed task breakdown.
- Run compatible coding agents concurrently in isolated Git worktrees.
- Observe real-time agent states (`starting`, `working`, `blocked`, `idle`, `completed`, `failed`, `cancelled`, `unknown`).
- Review terminal output, diffs, artifacts, and decisions from one interface.
- Resume interrupted sessions when the underlying agent supports it.
- Use the same local daemon and persistent state from both CLI and Tauri desktop client.

## Product Principles
- **Local first:** Source code, credentials, terminal streams, and orchestration state stay local by default.
- **Capability honesty:** Compatibility is reported per capability (`AgentCapabilities`), never a single boolean.
- **Human authority:** Blocked or idle states never trigger automatic approvals.
- **One runtime:** Desktop and CLI share one local daemon and persistent state.
- **Isolation by default:** Parallel writing runs receive exclusive Git worktree leases.
- **Replaceable clients:** Core crates have zero dependencies on Tauri, React, or TUI code.
- **Observable execution:** Every state transition and privileged action produces an immutable audit event.
- **Progressive delivery:** Validate M0 runtime feasibility before building broader orchestration.

## Scope (Version 0.1)
### Included
- Cross-platform local daemon (Windows, macOS, Linux).
- Rust CLI (`hexagents`) and Tauri 2 desktop client.
- Herdr-backed terminal sessions via local socket API and CLI.
- Repository workspaces and exclusive Git worktree leases.
- Task graph with dependencies and bounded parallelism.
- First-class adapters: Claude Code (`claude`), Codex (`codex`), OpenCode (`opencode`), Cursor Agent (`cursor`), plus Generic CLI fallback.
- State observation, logs, diffs, artifacts, cancellation, and single-use approval tokens.
- SQLite (WAL mode) persistence and session recovery.

### Explicitly Out of Scope (v0.1)
- Hosting foundation models or replacing agent subscriptions/auth.
- Auto-merging agent changes or auto-approving destructive/privileged commands.
- Cloud synchronization, remote execution, multi-user real-time editing, or plugin marketplace.
- Reimplementing a terminal emulator or PTY stack from scratch.

## Core Domain Model
- `Workspace`: Repository, branch, configuration, and runtime association.
- `Objective`: User-owned outcome and constraints.
- `Task`: Bounded unit of work with dependencies and acceptance criteria.
- `Run`: One execution attempt for a task.
- `AgentAdapter`: `probe()`, `launch()`, `resume()`, `prompt()`, `observe()`, `interrupt()`, `release()`.
- `AgentSession`: Agent identity, pane, session reference, state, and timestamps.
- `WorktreeLease`: Exclusive ownership of a worktree by one writing run.
- `ApprovalRequest`: Explicit user decision required before a protected action.
- `Artifact`: Diff, patch, log, plan, test output, screenshot, or report.
- `Event`: Immutable record of a domain transition.

## Security Requirements
- Never import ambient remote credentials without explicit authorization.
- Keep provider auth owned by each provider CLI; never copy credentials into HexAgents storage.
- Redact secrets before persisting terminal or event data.
- Separate approval requests from observed agent state; enforce short-lived single-use tokens.
- Apply least-privilege Tauri capabilities per window.

## First Vertical Slice Acceptance Criteria
1. CLI and desktop app connect to the same daemon instance.
2. Closing either client does not stop the running agent.
3. A running agent remains visible after client reconnection.
4. UI distinguishes `working`, `blocked`, `idle`, `failed`, and `unknown`.
5. Unknown state never produces an automatic approval.
6. Every command and state transition has a durable event record.
7. A complete run can be reconstructed from stored events and artifacts.
8. No provider credential is copied into HexAgents storage.
