//! Task graph validation, automatic seam-check insertion, and bounded parallel
//! execution orchestration for HexAgents.
//!
//! Architectural boundary: this crate has ZERO dependencies on Tauri, React,
//! or terminal UI crates.

pub mod error;
pub mod graph;
pub mod scheduler;

pub use error::{OrchestrationError, Result};
pub use graph::{GraphTask, SEAM_CHECK_TASK_ID, TaskGraph};
pub use scheduler::{
    BoundedScheduler, BoxFuture, ScheduleReport, TaskExecutionContext, TaskExecutionOutput,
    TaskExecutor,
};
