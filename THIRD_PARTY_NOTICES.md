# Third-Party Notices

HexAgents incorporates or interacts with the following third-party open-source software packages and external runtimes:

## Rust Core Dependencies

| Crate | License | Purpose |
| --- | --- | --- |
| `chrono` | MIT OR Apache-2.0 | UTC timestamps and duration arithmetic |
| `clap` | MIT OR Apache-2.0 | Command-line argument parsing |
| `rusqlite` (bundled SQLite) | MIT (SQLite: Public Domain) | Local WAL-mode SQLite persistence |
| `serde` / `serde_json` | MIT OR Apache-2.0 | Serialization and JSON protocol envelopes |
| `thiserror` | MIT OR Apache-2.0 | Structured domain, policy, and adapter error types |
| `tokio` | MIT | Asynchronous I/O and IPC runtime |
| `uuid` | Apache-2.0 OR MIT | Unique identifiers for workspaces, runs, sessions, events, and tokens |

## External Runtime Boundary

- **Herdr**: Consumed externally as a separate local CLI and Unix domain socket runtime (protocol v22). Herdr is not vendored or forked in this repository.
- **Coding Agent CLIs** (`claude`, `codex`, `opencode`, `cursor-agent`): Invoked as external user-installed binaries; HexAgents does not bundle, redistribute, or store provider credentials.
