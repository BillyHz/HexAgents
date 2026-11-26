use std::path::PathBuf;
use thiserror::Error;

/// Result alias for `herdr-client` operations.
pub type Result<T> = std::result::Result<T, HerdrError>;

/// Errors produced while discovering, connecting to, or communicating with Herdr.
#[derive(Debug, Error)]
pub enum HerdrError {
    #[error("failed to execute herdr binary '{binary}': {source}")]
    BinaryExecution {
        binary: String,
        #[source]
        source: std::io::Error,
    },

    #[error("unable to determine Herdr socket path")]
    SocketPathUnavailable,

    #[error("failed to connect to Herdr socket at '{}': {source}", path.display())]
    ConnectionFailed {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("I/O error communicating with Herdr: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization/deserialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Herdr protocol error [{code}]: {message}")]
    ProtocolError { code: String, message: String },

    #[error("unexpected Herdr response result: expected '{expected}', got '{actual}'")]
    UnexpectedResponse {
        expected: &'static str,
        actual: String,
    },

    #[error(
        "unsupported Herdr protocol version {server_protocol} (minimum supported: {min_supported})"
    )]
    UnsupportedProtocol {
        server_protocol: u32,
        min_supported: u32,
    },

    #[error("Herdr response id mismatch: expected '{expected}', got '{actual}'")]
    RequestIdMismatch { expected: String, actual: String },

    #[error("herdr CLI command '{command}' failed: {stderr}")]
    CliCommandFailed { command: String, stderr: String },

    #[error("timed out after {timeout_ms}ms waiting for Herdr server at '{}'", path.display())]
    ServerStartTimeout { path: PathBuf, timeout_ms: u64 },

    #[error("Herdr connection closed unexpectedly")]
    StreamClosed,

    #[error("invalid client request input: {0}")]
    InvalidInput(String),
}
