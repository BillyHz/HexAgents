//! Git worktree isolation and lease management for HexAgents.
//!
//! Architectural boundary: this crate wraps the external Git CLI behind a typed
//! Rust service with ZERO dependencies on Tauri, React, or terminal UI crates.

pub mod error;
pub mod git;

pub use error::{Result, WorkspaceError};
pub use git::GitWorktreeManager;
