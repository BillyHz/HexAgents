# Feature: M1 — CLI Vertical Slice
Status: completed
Branch: feat/m1-cli-vertical-slice

## Specs
- **S1:** "Create the Rust workspace and domain crate."
- **S2:** "Implement `hexagents doctor`."
- **S3:** "Implement `hexagents workspace open <path>`."
- **S4:** "Implement `hexagents agent list`."
- **S5:** "Implement `hexagents run --agent <name> --prompt <text>`."
- **S6:** "Persist runs, sessions, and events in SQLite."
- **S7:** "Add recorded protocol and terminal fixtures."

## Architectural Constraints (from PRD & AGENTS.md)
- `crates/domain` must NEVER depend on Tauri, React, SQLite, or Herdr transport crates (pure domain entities, state machine, capability honesty, approval/authority invariants).
- `crates/storage` uses SQLite in WAL mode (`rusqlite` with `bundled` feature for portable Windows/macOS/Linux builds), transactional writes, and secret redaction before persisting terminal logs or event payloads.
- Observed agent states (`working`, `blocked`, `idle`, `unknown`) NEVER authorize automatic approvals.
- Never copy provider credentials into HexAgents storage.
- A complete run must be reconstructible from stored events and artifacts.

## Tasks
- [x] T1 | S1, S6, S7 | delegated (backend-architect) | 7d55daf — Implemented `crates/domain`, `crates/storage` (SQLite WAL), recorded terminal fixtures (`fixtures/terminal/`), and Herdr v22 workspace/pane/agent methods.
- [x] T2 | S2, S3, S4, S5 | delegated (backend-architect) | 3686de7 — Implemented M1 CLI commands (`doctor` with DB health, `workspace open/list`, `agent list`, `run`, `runs`, `run-show`) and recorded protocol fixtures (`fixtures/protocol/`).
- [x] T3 | S1-S7 | delegated (qa-tester) | 7d55daf, 3686de7 — Fixed quoted-key secret redaction bypass and `ApprovalRequest`/`ApprovalToken` run-binding & state-transition security gaps; added 17 new security/WAL/fixture/CLI tests (59/59 passing), verdict `[ESTADO: APROBADO ✅]`.
- [x] T4 | S1-S7 | inline | pending — Updated `PLAN.md`, `CHECKLIST.md`, `MEMORY.md`, and `odd/tasks/m1-cli-vertical-slice.md` with verified results and commit evidence.

## Log
- **L1:** User authorized proceeding with M1: "continua con M1".
