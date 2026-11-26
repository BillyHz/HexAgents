# Feature: M0 — Runtime Feasibility
Status: in_progress
Branch: feat/m0-runtime-feasibility

## Specs
- **S1:** "Start or discover a local Herdr server."
- **S2:** "Negotiate API capabilities."
- **S3:** "List workspaces, panes, and detected agents."
- **S4:** "Subscribe to pane and agent-state events."
- **S5:** "Send input and read pane output."
- **S6:** "Verify Windows named-pipe and Unix-socket behavior." (Note: Herdr 0.9.3 on Windows uses AF_UNIX at `%APPDATA%\herdr\herdr.sock`; verify Windows AF_UNIX socket transport and cross-platform socket path handling.)
- **S7:** "Document any missing Herdr capabilities before considering a fork."
- **S8:** "Create the Cargo workspace and `herdr-client` crate. Capture the Herdr API schema as a development fixture. Implement connection, `ping`, snapshot, and event subscription. Implement a small CLI that lists panes and agent states."

## Tasks
- [x] T0 | S7, S8 | inline | pending — Initialize Git repo, scaffolding docs, ADR-001, and capture `fixtures/herdr/schema-v0.9.3-p22.json`.
- [ ] T1 | S1, S2, S3, S4, S5, S6, S8 | delegated (backend-architect) | pending — Create Cargo workspace (`Cargo.toml`), `crates/herdr-client` (socket discovery/start, protocol negotiation/ping, snapshot, workspaces/panes/agents, event subscription, send input, read pane output), and `crates/cli` (`hexagents doctor`, `panes`, `agents`, `watch`, `send`, `read`).
- [ ] T2 | S1-S6, S8 | delegated (qa-tester) | pending — Add unit, schema/fixture, boundary/error-handling, and live Windows Herdr smoke tests; run full `cargo test`, `cargo clippy`, `cargo fmt --check`, and issue QA verdict.
- [ ] T3 | S7 | inline | pending — Record verified M0 findings and any Herdr API gaps in `MEMORY.md` and `PLAN.md`, and finalize work-unit commits.

## Log
- **L1:** User provided the full `# HexAgents — Project Plan` ending with "Create the repository and execute M0 before designing additional orchestration features. The first implementation decision should be based on an observed Herdr API gap, not on an assumed need to fork the runtime." and confirmed: "procede, el repo es https://github.com/BillyHz/HexAgents.git, para los commits".
- **L2:** Observed local environment: `rustc 1.97.0` / `cargo 1.97.0` at `%USERPROFILE%\.cargo\bin`, `herdr 0.9.3` (protocol 22, schema_version 1, Windows socket `C:\Users\bilam\AppData\Roaming\herdr\herdr.sock`). Captured `fixtures/herdr/schema-v0.9.3-p22.json`.
