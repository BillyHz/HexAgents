//! Pure Rust Agent Adapter SDK, conformance test kit, and compatibility matrix
//! generator for HexAgents.
//!
//! Architectural boundary: this crate depends ONLY on `hexagents-domain` and standard
//! Rust/async utilities. It has ZERO dependencies on Tauri, React, or terminal UI crates.

pub mod adapter;
pub mod conformance;
pub mod error;
pub mod types;

pub use adapter::AgentAdapter;
pub use conformance::{
    ConformanceCheck, ConformanceReport, render_compatibility_matrix, run_adapter_conformance_suite,
};
pub use error::AdapterError;
pub use types::{
    AuthReadiness, InterruptPlan, InterruptStrategy, LaunchPlan, LaunchRequest, LaunchStrategy,
    ObservationConfidence, ObservedState, ProbeBinaryInfo, ProbeEnvironment, ProbeReport,
    PromptDelivery, PromptEnvelope, RawAgentSignal, SignalSource, normalize_standard_signal,
    validate_safe_arg, validate_session_ref,
};
