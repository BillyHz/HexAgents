# HexAgents Quick Start

HexAgents is a local-first desktop and CLI orchestration platform for running multiple coding agents safely, visibly, and in parallel using Herdr as the external terminal runtime.

## Prerequisites

- **Rust toolchain:** stable `1.97+` (`rustc`, `cargo`)
- **Git:** `git` CLI available on `PATH` (for worktree leases)
- **Herdr (optional for live PTY sessions):** `herdr` CLI & local server (protocol v22)
- **Coding agent CLIs (optional):** `claude`, `codex`, `opencode`, `cursor-agent`

## Build & Test

```powershell
# Build the Rust workspace
cargo build --workspace

# Run all unit, conformance, security, and CLI integration tests
cargo test --workspace
```

## Common CLI Commands

```powershell
# 1. Check Herdr runtime and SQLite WAL storage health
cargo run -p hexagents-cli -- doctor

# 2. Verify all 5 built-in adapters against the conformance suite
cargo run -p hexagents-cli -- adapters

# 3. Register a local repository as a workspace
cargo run -p hexagents-cli -- workspace open .

# 4. List registered workspaces and persisted runs
cargo run -p hexagents-cli -- workspace list
cargo run -p hexagents-cli -- runs

# 5. Export redacted audit logs (JSONL by default, or --json)
cargo run -p hexagents-cli -- audit export --json

# 6. Generate a redacted diagnostics bundle for troubleshooting
cargo run -p hexagents-cli -- diagnostics --output diagnostics.json --json
```

## Architecture & Further Reading

- [Adapter Compatibility Matrix](adapters/compatibility-matrix.md)
- [Security Model](security/security-model.md)
- [Product Requirements](../PRD.md)
