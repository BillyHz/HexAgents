//! Local SQLite (WAL mode) persistence layer for HexAgents.
//!
//! Enforces secret redaction before persisting prompts, terminal logs, artifacts,
//! and event payloads, and supports full run reconstruction from durable state.

pub mod db;
pub mod error;

use std::path::PathBuf;

pub use db::{CURRENT_SCHEMA_VERSION, ReconstructedRun, Storage, StorageHealth};
pub use error::{Result, StorageError};

/// Environment variable overriding the default SQLite database path.
pub const ENV_DB_PATH: &str = "HEXAGENTS_DB_PATH";

/// Resolves the SQLite database path using:
/// 1. Explicit CLI override (`--db`), if provided.
/// 2. `HEXAGENTS_DB_PATH` environment variable, if set and non-empty.
/// 3. Platform application data directory default.
pub fn resolve_db_path(override_path: Option<PathBuf>) -> PathBuf {
    if let Some(path) = override_path {
        return path;
    }

    if let Ok(env_path) = std::env::var(ENV_DB_PATH) {
        let trimmed = env_path.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    default_db_path()
}

/// Returns the platform default SQLite database path:
/// - Windows: `%LOCALAPPDATA%\hexagents\hexagents.db`
/// - Unix: `$XDG_DATA_HOME/hexagents/hexagents.db` or `~/.local/share/hexagents/hexagents.db`
pub fn default_db_path() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA")
            && !local_app_data.trim().is_empty()
        {
            return PathBuf::from(local_app_data)
                .join("hexagents")
                .join("hexagents.db");
        }
        if let Ok(profile) = std::env::var("USERPROFILE")
            && !profile.trim().is_empty()
        {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("hexagents")
                .join("hexagents.db");
        }
        PathBuf::from("hexagents.db")
    }

    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg).join("hexagents").join("hexagents.db");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("hexagents")
                .join("hexagents.db");
        }
        PathBuf::from("hexagents.db")
    }
}
