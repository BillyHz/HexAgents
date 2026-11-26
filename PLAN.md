# PLAN — HexAgents Execution Roadmap

## Phase 0: Repository & Documentation Scaffolding (Completed ✅)
- [x] Initialize Git repository (`main`) and configure `origin` (`https://github.com/BillyHz/HexAgents.git`)
- [x] Create persistent agent documentation (`AGENTS.md`, `PRD.md`, `PLAN.md`, `MEMORY.md`, `CHECKLIST.md`, `design/tokens.css`, `.gitignore`, `.env.example`)
- [x] Capture local Herdr API schema fixture (`fixtures/herdr/schema-v0.9.3-p22.json`)
- [x] Write `docs/architecture/ADR-001-external-herdr-runtime.md`

## M0 — Runtime Feasibility (Completed ✅)
- [x] Create Cargo workspace (`Cargo.toml`) with `crates/herdr-client` and `crates/cli`
- [x] Discover or start a local Herdr server (`herdr status` / socket path resolution)
- [x] Implement newline-delimited JSON socket client (`ping`, capability/protocol negotiation, snapshot, event subscription)
- [x] Implement pane listing, workspace listing, and detected agent state display
- [x] Implement sending input (`send_input` / `pane` send) and reading pane output
- [x] Implement `hexagents` M0 CLI commands (`doctor`, `panes`, `agents`, `watch`, `send`, `read`, `server start`)
- [x] Verify Windows Named Pipe (`\\.\pipe\<socket_path>`) and Unix socket behavior with recorded fixtures, mock IPC tests, and live smoke test against local Herdr 0.9.3
- [x] Document observed Herdr API capabilities and gaps in `MEMORY.md`

## M1 — CLI Vertical Slice (Completed ✅)
- [x] Add `crates/domain` (pure domain entities, `AgentState` state machine, 7-field `AgentCapabilities`, single-use `ApprovalToken`, linear-time `redact_secrets`)
- [x] Add `crates/storage` (SQLite WAL mode via `rusqlite` `bundled`, foreign keys, redaction-on-write, `reconstruct_run`)
- [x] Extend `crates/herdr-client` with `workspace.create`, `pane.split`, `agent.start`, `agent.prompt`
- [x] Add recorded protocol (`fixtures/protocol/`) and terminal (`fixtures/terminal/`) fixtures
- [x] Implement `hexagents doctor` (with SQLite WAL health), `workspace open/list`, `agent list`, `run`, `runs`, and `run-show`

## M2 — Desktop Vertical Slice (Completed ✅)
- [x] Add `crates/protocol` (versioned local API messages, forward-compatible unknown-field handling)
- [x] Add `crates/daemon` (`HexAgentsService` + cross-platform Unix socket / Windows Named Pipe IPC server & reconnect recovery)
- [x] Create `apps/desktop/src-tauri` (Tauri 2 shell with 7 least-privilege commands & `capabilities/default.json`)
- [x] Create `apps/desktop` (React + TypeScript + Vite workbench over `design/tokens.css`, live terminal viewer, blocked-agent alert banner, safe prompt composer & cancel, reconnect state restoration, Vitest tests)

## M3 — Parallel Isolated Execution (Completed ✅)
- [x] Add `crates/workspace` (`GitWorktreeManager`: exclusive `WorktreeLease`, overlapping lease rejection, redacted diff artifact capture, safe cleanup of abandoned worktrees)
- [x] Add `crates/orchestration` (`TaskGraph` DAG validation + automatic final `seam-check` task + `BoundedScheduler`)

## M4 — First-Class Adapters (Completed ✅)
- [x] Add `crates/agent-sdk` (`AgentAdapter` trait, injectable `ProbeEnvironment`, 9-check conformance test kit, compatibility matrix renderer)
- [x] Implement `adapters/claude`, `adapters/codex`, `adapters/opencode`, `adapters/cursor`, and `adapters/generic-cli`
- [x] Publish evidence-backed `docs/adapters/compatibility-matrix.md`

## M5 — Approvals and Policy (Completed ✅)
- [x] Add `crates/policy` (`PolicyEngine` path-escape & command-injection guards, `ApprovalBroker` single-use run-bound tokens, `export_audit_log` with secret redaction, adversarial security test suite)
- [x] Publish `docs/security/security-model.md`

## M6 — Public Preview (Completed ✅)
- [x] Add `hexagents adapters`, `hexagents audit export`, and `hexagents diagnostics` (redacted bundle)
- [x] Add multi-stage non-root `Dockerfile`, `docker-compose.yml` with healthcheck, `.dockerignore`
- [x] Add `.github/workflows/ci.yml` (3-OS Rust + Desktop UI + Tauri check) and `.github/workflows/release.yml` (CLI archives + SHA-256 + Tauri signing hooks)
- [x] Add `docs/quick-start.md`, `LICENSE` (Apache-2.0), and `THIRD_PARTY_NOTICES.md`
