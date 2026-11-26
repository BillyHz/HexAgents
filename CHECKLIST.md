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
