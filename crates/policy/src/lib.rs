//! Security policy engine, explicit human approval broker, and redacted audit
//! exporter for HexAgents.
//!
//! Architectural boundary: depends only on `hexagents-domain` and `hexagents-storage`.
//! Zero UI, Tauri, or terminal framework dependencies.

pub mod audit;
pub mod broker;
pub mod engine;
pub mod error;

pub use audit::{AuditExport, AuditFormat, export_audit_log, render_audit_log};
pub use broker::ApprovalBroker;
pub use engine::{
    AdapterPermission, AdapterPermissions, CommandDecision, PolicyEngine, ProtectedActionKind,
};
pub use error::PolicyError;
