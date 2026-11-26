# MEMORY — Architecture Decisions & Technical Log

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
