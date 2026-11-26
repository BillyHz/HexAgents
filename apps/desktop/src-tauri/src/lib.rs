//! Constrained Tauri 2 desktop shell for HexAgents.
//!
//! Architectural boundary: all orchestration, persistence, redaction, and Herdr
//! integration lives in `hexagents-daemon`. This crate only registers narrow,
//! least-privilege Tauri commands that delegate directly to [`HexAgentsService`].

pub mod commands;

use std::sync::Arc;

use commands::AppState;
use hexagents_daemon::{DaemonConfig, HexAgentsService};

/// Boots the Tauri 2 application with the shared [`HexAgentsService`] managed as state.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let service = HexAgentsService::new(DaemonConfig::default())
        .expect("failed to initialize HexAgentsService");

    tauri::Builder::default()
        .manage(AppState::new(Arc::new(service)))
        .invoke_handler(tauri::generate_handler![
            commands::daemon_handshake,
            commands::get_runtime_snapshot,
            commands::open_workspace,
            commands::list_agents,
            commands::submit_prompt,
            commands::cancel_run,
            commands::read_terminal_output,
        ])
        .run(tauri::generate_context!())
        .expect("error while running HexAgents desktop application");
}
