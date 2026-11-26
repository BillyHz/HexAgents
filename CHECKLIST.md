# CHECKLIST — Quality & Acceptance Verification

## M0 — Runtime Feasibility
- [ ] `cargo fmt --all -- --check` passes cleanly
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes with zero warnings
- [ ] `cargo test --workspace` passes all unit, protocol fixture, and boundary tests
- [ ] `hexagents doctor` reports Rust/Herdr binary availability, socket path, and server reachability
- [ ] `herdr-client` parses and validates requests/responses/events against `fixtures/herdr/schema-v0.9.3-p22.json`
- [ ] Unknown JSON fields in Herdr responses/events are ignored gracefully (forward compatibility)
- [ ] `herdr-client` handles missing socket / server-not-running with typed, actionable errors (never panics)
- [ ] Live smoke test (opt-in / verified locally) proves: discover/connect to Herdr server, `ping`/handshake, snapshot (workspaces/panes/agents), event subscription, send input, and read pane output on Windows
- [ ] No hardcoded credentials or secret leaks in code, logs, or fixtures
- [ ] Observed Herdr API gaps (if any) are documented in `MEMORY.md`
