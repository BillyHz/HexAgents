# Feature: M2 — Desktop Vertical Slice
Status: completed
Branch: feat/m2-desktop-vertical-slice

## Specs
- **S1:** "Create the Tauri shell and constrained command surface."
- **S2:** "Display workspace, agent, task, and activity views."
- **S3:** "Render live terminal output."
- **S4:** "Surface blocked-agent notifications."
- **S5:** "Allow safe prompt submission and cancellation."
- **S6:** "Restore UI state after reconnecting to the daemon."
- **S7:** "The desktop app exposes the same runtime without duplicating business logic." (Shared `crates/protocol` + `crates/daemon` local IPC API and `HexAgentsService` used by both CLI and Tauri.)

## Tasks
- [ ] T1 | S1, S6, S7 | delegated (backend-architect) | pending — Implement `crates/protocol` (versioned local API messages & schema), `crates/daemon` (shared `HexAgentsService` + local IPC server over Unix socket / Windows Named Pipe + crash-safe state query), and Tauri 2 Rust backend (`apps/desktop/src-tauri/`) with narrow least-privilege commands and `capabilities/default.json`.
- [ ] T2 | S2, S3, S4, S5, S6 | delegated (frontend-designer) | pending — Create `pnpm-workspace.yaml` and `apps/desktop/` (React + TypeScript + Vite) consuming `design/tokens.css`, with Workspace/Agent/Task/Activity views, live terminal output panel, blocked-agent alert banner, safe prompt submission & cancellation, daemon reconnect recovery, and Vitest component tests.
- [ ] T3 | S1-S7 | delegated (qa-tester) | pending — Verify `cargo fmt`, `cargo clippy`, `cargo test --workspace`, and `pnpm test` + `pnpm build` in `apps/desktop`, including Tauri command/daemon integration tests and UI component tests.
- [ ] T4 | S1-S7 | inline | pending — Commit M2 work units and update `PLAN.md`, `CHECKLIST.md`, `MEMORY.md`, and `odd/tasks/m2-desktop-vertical-slice.md`.

## Log
- **L1:** User authorized completing M2 through M6: "sigue con M2 y completa todas las etapas hasta finalizar el proyecto".
