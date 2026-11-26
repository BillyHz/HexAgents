# MEMORY — Architecture Decisions & Technical Log

### [2026-11-26] - M2–M6 Completed: Full v0.1 Platform Verified (104/104 Automated Tests)
- **Context:** Completed Milestones M2 (Desktop Vertical Slice & Shared Daemon), M3 (Parallel Isolated Execution), M4 (First-Class Adapters), M5 (Approvals & Policy), and M6 (Public Preview, CI/CD & Packaging).
- **Resolution:**
  - **M2:** Implemented `crates/protocol`, `crates/daemon` (shared `HexAgentsService` + cross-platform Unix/Named Pipe IPC), `apps/desktop/src-tauri` (7 least-privilege Tauri 2 commands, `capabilities/default.json` with `core:default` only), and `apps/desktop` (React + TypeScript + Vite workbench over `design/tokens.css`, 5 Vitest tests).
  - **M3:** Implemented `crates/workspace` (`GitWorktreeManager` with exclusive `WorktreeLease`, redacted diff capture, safe cleanup verified on real temporary Git repos) and `crates/orchestration` (`TaskGraph` DAG, cycle detection, bounded parallel scheduler, automatic `seam-check` task).
  - **M4:** Implemented `crates/agent-sdk` (7-method `AgentAdapter`, 9-check conformance suite, matrix generator) + 5 adapters (`claude`, `codex`, `opencode`, `cursor`, `generic-cli`) + `docs/adapters/compatibility-matrix.md`.
  - **M5:** Implemented `crates/policy` (`PolicyEngine` path-escape/command-injection/adapter-permission guards, `ApprovalBroker` single-use run-bound tokens, redacted audit export, 11 adversarial security tests) + `docs/security/security-model.md`.
  - **M6:** Added `hexagents adapters`, `audit export`, `diagnostics`, multi-stage non-root `Dockerfile`, `docker-compose.yml`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `docs/quick-start.md`, `LICENSE`, and `THIRD_PARTY_NOTICES.md`.
  - **Final QA Fixes Caught & Resolved:** Removed `--locked` from `Dockerfile` and `release.yml` (since `Cargo.lock` is gitignored) and aligned `pnpm/action-setup` to `version: 11` in `ci.yml` and `release.yml` to match `pnpm-workspace.yaml` (`allowBuilds`).
  - **Verification:** **104 passed, 0 failed** (97 Rust workspace + 2 Tauri shell + 5 Desktop UI), `cargo fmt` clean, `cargo clippy -- -D warnings` 0 warnings, `pnpm --dir apps/desktop build` clean.
- **Impact:** HexAgents v0.1 is feature-complete across M0–M6, audited, and ready for branch merge/push and release tagging.

### [2026-11-26] - M1 Completed: Pure Domain, SQLite WAL Storage & QA Security Hardening
- **Context:** Executed M1 (CLI Vertical Slice) on branch `feat/m1-cli-vertical-slice` to establish `crates/domain`, `crates/storage` (SQLite WAL), recorded fixtures, and full CLI persistence commands.
- **Resolution:**
  - Implemented `crates/domain` with zero UI/SQLite/Tokio/`herdr-client` dependencies (`chrono`, `serde`, `serde_json`, `thiserror`, `uuid` only).
  - Implemented `crates/storage` with `rusqlite` (`bundled`), `PRAGMA journal_mode = WAL`, `PRAGMA foreign_keys = ON`, `PRAGMA busy_timeout = 5000`, mandatory secret redaction before write, and `reconstruct_run`.
  - Extended `crates/herdr-client` with protocol v22 `workspace.create`, `pane.split`, `agent.start`, and `agent.prompt`.
  - **QA Security Fixes Caught & Resolved:**
    1. Fixed `redact_key_value_assignments` in `crates/domain/src/redaction.rs` so quoted JSON keys in plain-text terminal logs (`"password":"..."`, `"secret":"..."`) are redacted instead of bypassed.
    2. Hardened `ApprovalRequest::approve` (rejects non-`Pending` requests, preventing re-approval of `Denied` requests), `ApprovalToken::issue` (rejects expired requests), and bound `ApprovalToken` to `run_id` (`validate_and_consume_for_run`).
  - **Verification:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` (**59 passed, 0 failed**) all green.
- **Impact:** M1 is complete and approved (`7d55daf`, `3686de7`). M2 (Tauri 2 Desktop Client) can expose these same Rust services cleanly behind narrow Tauri commands without duplicating business logic.

### [2026-11-26] - M0 Verified: Windows Named Pipe Transport & Herdr Protocol v22 Findings
- **Context:** Executed M0 (Runtime Feasibility) by implementing `crates/herdr-client` and `crates/cli` (`hexagents`) and validating against local `herdr 0.9.3` (protocol 22, schema version 1) on Windows.
- **Resolution:**
  - **Windows IPC Transport (Critical Correction):** Although `herdr status` prints `socket: C:\Users\bilam\AppData\Roaming\herdr\herdr.sock`, on Windows Herdr 0.9.3 writes a `<pid>:<timestamp_nanos>` marker file to `herdr.sock` and listens on a **Windows Named Pipe** at `\\.\pipe\<socket_path>`. `crates/herdr-client` connects natively via `tokio::net::windows::named_pipe::ClientOptions` (with `ERROR_PIPE_BUSY` retry) on Windows and `tokio::net::UnixStream` on Unix.
  - **Protocol v22 Methods Verified:** `ping`, `session.snapshot`, `workspace.list`, `pane.list`, `agent.list`, `events.subscribe`, `pane.send_text`, `pane.send_keys`, `pane.send_input`, `pane.read`.
  - **Protocol v22 Limitations Recorded (Non-blocking for M0, no fork required):**
    1. `pane.agent_status_changed`, `pane.scroll_changed`, and `pane.output_matched` are per-pane subscriptions requiring `pane_id` (no wildcard/global subscription). Clients monitoring all panes must subscribe to global `pane.created` / `pane.agent_detected` plus attach per-pane subscriptions.
    2. Wire events use both snake_case (`EventEnvelope`) and dot-separated (`SubscriptionEventEnvelope`) naming styles; `WireEventEnvelope::into_typed()` normalizes both.
    3. On Windows, `herdr 0.9.3` reports `live_handoff=false`, `detached_server_daemon=false`, `ssh_agent_registration=false`, `surface_interest=true`, `health_check=true`.
  - **QA Bugfix:** Fixed `PaneOutputMatchedEvent` in `crates/herdr-client/src/protocol.rs` to match `schema-v0.9.3-p22.json` (`{ pane_id, matched_line, read: PaneReadResult }`), where `workspace_id` and `revision` live inside `read`.
  - **Verification:** `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (28 passed, 0 failed), and live Windows smoke test (`server start`, `doctor`, `panes`, `agents`, `server stop`) all passed.
- **Impact:** M0 is complete and approved. Forking Herdr is NOT needed. M1 (`crates/domain`, `crates/storage`, SQLite WAL, `run`) can build directly on `crates/herdr-client`.

### [2026-11-26] - Initial Environment & Herdr 0.9.3 Boundary Discovery
- **Context:** Initialized HexAgents workspace on Windows (`c:\Proyectos\HexAgents`) with remote `https://github.com/BillyHz/HexAgents.git` to execute M0 (Runtime Feasibility).
- **Resolución:**
  - Verified local toolchain: `rustc 1.97.0` and `cargo 1.97.0` installed at `%USERPROFILE%\.cargo\bin` (note: not in default PowerShell `PATH`, must prepend when invoking via shell).
  - Verified `herdr 0.9.3` (`x86_64-pc-windows-msvc`), protocol `22`, schema version `1`, endpoint protocol generation `1`.
  - Discovered that on Windows, Herdr 0.9.3 exposes a local Unix domain socket (`AF_UNIX`) at `%APPDATA%\herdr\herdr.sock` rather than a Windows named pipe.
  - Captured the full bundled Herdr API schema (272 KB) at `fixtures/herdr/schema-v0.9.3-p22.json`.
- **Impact:** `crates/herdr-client` must support AF_UNIX sockets on both Unix and Windows (using `uds_windows` or Tokio/Windows AF_UNIX support) and resolve the socket path dynamically from `HEXAGENTS_HERDR_SOCKET`, `herdr status`, or platform defaults.

### [2026-11-26] - ADR-001: Consume Herdr Externally Before Considering Any Fork
- **Context:** HexAgents needs PTY management, panes, detach/reattach, and agent state detection without reimplementing a terminal stack from scratch.
- **Resolución:** Accepted external integration via Herdr CLI and local socket API (see `docs/architecture/ADR-001-external-herdr-runtime.md`). Any future fork requires documented M0/M1 API blocker evidence.
- **Impact:** Keeps HexAgents focused on orchestration, worktree leases, adapters, and approvals while maintaining a clean replaceable runtime boundary.
