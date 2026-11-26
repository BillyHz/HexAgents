# ADR-001: Consume Herdr Externally as the Initial Terminal Runtime

- **Date:** 2026-11-26
- **Status:** Accepted
- **Milestone:** M0 — Runtime Feasibility

## Context
HexAgents requires reliable cross-platform PTY management, persistent detached/reattached terminal sessions, pane inspection, and initial coding-agent state detection. Rebuilding a cross-platform terminal multiplexer and PTY stack from scratch would delay delivering orchestration, Git worktree isolation, and approval workflows.

Local inspection of `herdr 0.9.3` confirms it provides:
- A versioned local socket API (protocol `22`, schema version `1`) with an introspectable JSON schema (`herdr api schema --json`).
- Commands for server lifecycle (`herdr server`, `herdr status`, `herdr server stop`), workspaces, panes, agents, and snapshots (`herdr api snapshot`).
- Built-in agent state integrations for Claude Code, Codex, OpenCode, Cursor Agent, and others.
- Cross-platform socket transport (Unix domain socket `AF_UNIX`, including `%APPDATA%\herdr\herdr.sock` on Windows).

## Decision
HexAgents will consume Herdr as an external runtime through its documented local socket API and CLI (`crates/herdr-client`).

1. Herdr owns PTY processes, panes, screen state, detach/reattach, and supported terminal session restoration.
2. HexAgents owns objectives, task graphs, worktree leases, adapter capability contracts, approval tokens, audit logs, and durable SQLite state.
3. Forking Herdr is explicitly deferred until M0/M1 records a concrete, validated API blocker that cannot be met through Herdr's supported surfaces or upstreamed.

## Consequences
- **Positive:** Immediate access to a battle-tested Rust terminal runtime; keeps HexAgents core small, modular, and testable with recorded JSON fixtures.
- **Negative:** Dependent on Herdr's socket protocol versioning (`protocol: 22`); requires strict protocol negotiation and tolerant deserialization (ignoring unknown fields).
- **Mitigation:** Capture versioned schema fixtures in `fixtures/herdr/`, enforce capability/protocol checks on connect, and isolate all Herdr-specific types inside `crates/herdr-client`.
