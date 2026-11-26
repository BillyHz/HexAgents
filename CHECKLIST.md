# CHECKLIST — Quality & Acceptance Verification

## M0 — Runtime Feasibility
- [x] `cargo fmt --all -- --check` passes cleanly
- [x] `cargo clippy --workspace --all-targets -- -D warnings` passes with zero warnings
- [x] `cargo test --workspace` passes all unit, protocol fixture, mock IPC, and CLI smoke tests (28/28 passed)
- [x] `hexagents doctor` reports Herdr binary availability, socket path, and server reachability
- [x] `herdr-client` parses and validates requests/responses/events against `fixtures/herdr/schema-v0.9.3-p22.json`
- [x] Unknown JSON fields in Herdr responses/events are ignored gracefully (forward compatibility)
- [x] `herdr-client` handles missing socket / server-not-running with typed, actionable errors (never panics)
- [x] Live smoke test (verified locally on Windows) proves: discover/connect to Herdr server, `ping`/handshake, snapshot (workspaces/panes/agents), event subscription, send input, and read pane output
- [x] No hardcoded credentials or secret leaks in code, logs, or fixtures
- [x] Observed Herdr API gaps and Windows Named Pipe transport behavior are documented in `MEMORY.md`

## M1 — CLI Vertical Slice
- [x] `crates/domain` has zero dependencies on Tokio, SQLite, Herdr, Tauri, or UI crates
- [x] `AgentState` transition matrix is validated and `authorizes_auto_approval()` always returns `false`
- [x] `ApprovalToken` enforces expiry, single-use replay rejection, action binding, and `run_id` binding
- [x] `crates/storage` runs SQLite in WAL mode with foreign keys enabled and redacts secrets before writing
- [x] Raw secrets never appear in `reconstruct_run`, SQLite tables, or raw `.db`/WAL bytes
- [x] `hexagents doctor`, `workspace open/list`, `agent list`, `run`, `runs`, and `run-show` verified end-to-end
- [x] Recorded protocol v22 and terminal fixtures validated in automated tests
- [x] `cargo fmt`, `cargo clippy -- -D warnings`, and `cargo test --workspace` pass (59/59 passed)
