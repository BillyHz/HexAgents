# AGENTS.md — HexAgents Engineering Rules

## Overview
HexAgents is a local-first desktop and CLI orchestration platform for running multiple coding agents safely, visibly, and in parallel. It consumes Herdr as an external terminal runtime via its local socket API and CLI.

## Tech Stack
- **Core, Daemon, CLI, Runtime Client:** Rust (edition 2024 / stable 1.97+), Tokio async runtime, Serde.
- **Desktop Client (M2+):** Tauri 2 + React + TypeScript (pnpm workspace).
- **Local Persistence (M1+):** SQLite in WAL mode.
- **Terminal Runtime:** External `herdr` CLI & local Unix domain socket API (protocol v22).
- **Git Isolation (M3+):** Git CLI behind a typed Rust service (`worktree` leases).

## Commands
On Windows, if `cargo` is not in default `PATH`, prepend `$env:USERPROFILE\.cargo\bin`.

```powershell
# Build entire Rust workspace
cargo build --workspace

# Run all Rust tests
cargo test --workspace

# Format check & lint
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings

# Run HexAgents CLI
cargo run -p hexagents-cli -- --help
```

## Architectural Boundaries
1. **Replaceable Clients:** Core domain (`crates/domain`), orchestration, and `herdr-client` must NEVER depend on Tauri, React, or terminal UI crates.
2. **External Herdr Boundary:** Do not fork Herdr. Consume it via its local socket API and CLI. Document any API gap in `MEMORY.md` and `docs/architecture/` before considering a fork.
3. **Capability Honesty:** Never represent adapter support as a single boolean. Report structured `AgentCapabilities` and expose `unknown` rather than guessing.
4. **Human Authority:** Observed agent states (`working`, `blocked`, `idle`, `unknown`) NEVER authorize automatic permission approvals. Privileged actions require explicit, short-lived, single-action approval tokens.
5. **Security by Default:** Never copy provider credentials into HexAgents storage. Redact secrets before persisting terminal logs or event streams.
6. **Commit Convention:** Conventional Commits only (`feat:`, `fix:`, `docs:`, `chore:`, `test:`, `refactor:`). Never add `Co-Authored-By` or AI attribution trailers.

## Project Memory Files
- `PRD.md`: Product requirements, scope, architecture, and milestones.
- `PLAN.md`: Active execution checklist by milestone.
- `MEMORY.md`: Architecture Decision Records (ADRs), observed runtime facts, and resolved bugs.
- `CHECKLIST.md`: QA verification and acceptance criteria.
- `odd/tasks/`: Active feature specifications and task logs.
