# PLAN — HexAgents Execution Roadmap

## Phase 0: Repository & Documentation Scaffolding
- [x] Initialize Git repository (`main`) and configure `origin` (`https://github.com/BillyHz/HexAgents.git`)
- [x] Create persistent agent documentation (`AGENTS.md`, `PRD.md`, `PLAN.md`, `MEMORY.md`, `CHECKLIST.md`, `design/tokens.css`, `.gitignore`, `.env.example`)
- [x] Capture local Herdr API schema fixture (`fixtures/herdr/schema-v0.9.3-p22.json`)
- [x] Write `docs/architecture/ADR-001-external-herdr-runtime.md`

## M0 — Runtime Feasibility (Completed ✅)
**Outcome:** HexAgents can control Herdr without modifying Herdr.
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
- [x] Verify domain purity, WAL persistence, secret redaction, and CLI E2E tests (59/59 passing)

## M2 — Desktop Vertical Slice
- [ ] Create `apps/desktop` (Tauri 2 + React + TypeScript) over shared Rust application services
- [ ] Constrained Tauri command surface, live terminal view, blocked-agent notifications, reconnect state recovery

## M3 — Parallel Isolated Execution
- [ ] Add `crates/orchestration` and `crates/workspace` (exclusive Git worktree leases)
- [ ] Bounded parallel scheduling, per-task diff/artifact capture, seam-check task, safe cleanup

## M4 — First-Class Adapters
- [ ] Add `crates/agent-sdk` and adapters for `claude`, `codex`, `opencode`, `cursor`, and `generic-cli`
- [ ] Conformance test kit and evidence-backed compatibility matrix

## M5 — Approvals and Policy
- [ ] Add `crates/policy` with single-use approval tokens, command/path policies, secret redaction, adversarial tests

## M6 — Public Preview
- [ ] Signed installers, redacted diagnostics bundle, crash-safe recovery, quick-start docs
