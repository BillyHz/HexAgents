//! Shared HexAgents orchestration service and cross-platform local IPC daemon.
//!
//! Architectural boundary: this crate depends only on `hexagents-domain`,
//! `hexagents-storage`, `herdr-client`, and `hexagents-protocol` — never on Tauri,
//! React, or any UI framework — so CLI, daemon IPC, and desktop shell execute the
//! exact same business logic.

pub mod error;
pub mod ipc;
pub mod service;

use std::path::PathBuf;

pub use error::{DaemonError, Result};
pub use ipc::{DaemonClient, DaemonServer, DaemonServerHandle, to_windows_pipe_name};
pub use service::{DaemonConfig, HexAgentsService};

/// Environment variable overriding the default local HexAgents daemon IPC endpoint.
pub const ENV_DAEMON_SOCKET: &str = "HEXAGENTS_DAEMON_SOCKET";

/// Resolves the platform default local daemon IPC endpoint path.
pub fn default_daemon_endpoint() -> PathBuf {
    if let Ok(env_path) = std::env::var(ENV_DAEMON_SOCKET) {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(windows)]
    {
        PathBuf::from(r"\\.\pipe\hexagents-daemon")
    }

    #[cfg(not(windows))]
    {
        if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR")
            && !runtime_dir.trim().is_empty()
        {
            return PathBuf::from(runtime_dir)
                .join("hexagents")
                .join("daemon.sock");
        }
        std::env::temp_dir().join("hexagents-daemon.sock")
    }
}
