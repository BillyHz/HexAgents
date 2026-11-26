use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::process::Command;

use crate::client::HerdrClient;
use crate::error::{HerdrError, Result};

/// Environment variable overriding the `herdr` executable path or command name.
pub const ENV_HERDR_BIN: &str = "HEXAGENTS_HERDR_BIN";

/// Environment variable overriding the Herdr local socket path.
pub const ENV_HERDR_SOCKET: &str = "HEXAGENTS_HERDR_SOCKET";

/// Default `herdr` binary name resolved via `PATH`.
pub const DEFAULT_HERDR_BIN: &str = "herdr";

/// Parsed summary of `herdr status` CLI output.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct HerdrCliStatus {
    pub client_version: Option<String>,
    pub client_channel: Option<String>,
    pub client_protocol: Option<u32>,
    pub server_status: Option<String>,
    pub socket_path: Option<PathBuf>,
}

/// Resolution helpers for finding the `herdr` binary, locating its socket,
/// querying CLI status, and starting the headless server when requested.
#[derive(Debug, Clone)]
pub struct HerdrDiscovery {
    binary: String,
}

impl Default for HerdrDiscovery {
    fn default() -> Self {
        Self::from_env()
    }
}

impl HerdrDiscovery {
    /// Creates a discovery helper using `HEXAGENTS_HERDR_BIN` if set, otherwise `"herdr"`.
    pub fn from_env() -> Self {
        Self {
            binary: resolve_binary_name(),
        }
    }

    /// Creates a discovery helper pinned to a specific binary path or name.
    pub fn with_binary(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    /// Returns the configured `herdr` binary path or command name.
    pub fn binary(&self) -> &str {
        &self.binary
    }

    /// Queries `<herdr> --version` and returns the trimmed version string.
    pub async fn binary_version(&self) -> Result<String> {
        let output = Command::new(&self.binary)
            .arg("--version")
            .output()
            .await
            .map_err(|source| HerdrError::BinaryExecution {
                binary: self.binary.clone(),
                source,
            })?;

        if !output.status.success() {
            return Err(HerdrError::CliCommandFailed {
                command: format!("{} --version", self.binary),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }

        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    /// Runs `<herdr> status` and parses its structured output.
    pub async fn cli_status(&self) -> Result<HerdrCliStatus> {
        let output = Command::new(&self.binary)
            .arg("status")
            .output()
            .await
            .map_err(|source| HerdrError::BinaryExecution {
                binary: self.binary.clone(),
                source,
            })?;

        if !output.status.success() {
            return Err(HerdrError::CliCommandFailed {
                command: format!("{} status", self.binary),
                stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        Ok(parse_status_output(&stdout))
    }

    /// Resolves the Herdr local socket path in precedence order:
    /// 1. `HEXAGENTS_HERDR_SOCKET` environment variable
    /// 2. `socket:` reported by `herdr status`
    /// 3. Platform default (`%APPDATA%\herdr\herdr.sock` on Windows, XDG/home on Unix)
    pub async fn resolve_socket_path(&self) -> Result<PathBuf> {
        if let Some(env_path) = env_non_empty(ENV_HERDR_SOCKET) {
            return Ok(PathBuf::from(env_path));
        }

        if let Ok(status) = self.cli_status().await
            && let Some(path) = status.socket_path
        {
            return Ok(path);
        }

        default_socket_path().ok_or(HerdrError::SocketPathUnavailable)
    }

    /// Spawns `herdr server` as a detached background process.
    pub fn spawn_server_detached(&self) -> Result<()> {
        let mut cmd = std::process::Command::new(&self.binary);
        cmd.arg("server")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW detaches the daemon cleanly
            // without combining mutually-exclusive DETACHED_PROCESS + CREATE_NO_WINDOW flags.
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }

        cmd.spawn().map_err(|source| HerdrError::BinaryExecution {
            binary: self.binary.clone(),
            source,
        })?;

        Ok(())
    }

    /// Ensures a local Herdr server is reachable at `socket_path`.
    ///
    /// Returns `Ok(false)` if the server was already running, or `Ok(true)` if
    /// this call launched it and confirmed readiness via `ping`.
    pub async fn ensure_server_running(
        &self,
        socket_path: &Path,
        timeout: Duration,
    ) -> Result<bool> {
        if is_server_reachable(socket_path).await {
            return Ok(false);
        }

        self.spawn_server_detached()?;

        let deadline = Instant::now() + timeout;
        loop {
            if is_server_reachable(socket_path).await {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Err(HerdrError::ServerStartTimeout {
                    path: socket_path.to_path_buf(),
                    timeout_ms: timeout.as_millis() as u64,
                });
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}

/// Resolves the `herdr` binary name from `HEXAGENTS_HERDR_BIN` or defaults to `"herdr"`.
pub fn resolve_binary_name() -> String {
    env_non_empty(ENV_HERDR_BIN).unwrap_or_else(|| DEFAULT_HERDR_BIN.to_string())
}

/// Returns the platform-default Herdr local socket path without invoking the CLI.
pub fn default_socket_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env_non_empty("APPDATA")
            .map(|appdata| PathBuf::from(appdata).join("herdr").join("herdr.sock"))
    }

    #[cfg(unix)]
    {
        if let Some(runtime_dir) = env_non_empty("XDG_RUNTIME_DIR") {
            return Some(PathBuf::from(runtime_dir).join("herdr").join("herdr.sock"));
        }
        if let Some(state_home) = env_non_empty("XDG_STATE_HOME") {
            return Some(PathBuf::from(state_home).join("herdr").join("herdr.sock"));
        }
        env_non_empty("HOME").map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("state")
                .join("herdr")
                .join("herdr.sock")
        })
    }
}

/// Parses the section-indented output of `herdr status`.
pub fn parse_status_output(output: &str) -> HerdrCliStatus {
    let mut parsed = HerdrCliStatus::default();
    let mut section = "";

    for raw_line in output.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if !raw_line.starts_with(' ') && !raw_line.starts_with('\t') && trimmed.ends_with(':') {
            section = trimmed.trim_end_matches(':');
            continue;
        }

        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if value.is_empty() {
            continue;
        }

        match (section, key) {
            ("client", "version") => parsed.client_version = Some(value.to_string()),
            ("client", "channel") => parsed.client_channel = Some(value.to_string()),
            ("client", "protocol") => parsed.client_protocol = value.parse::<u32>().ok(),
            ("server", "status") => parsed.server_status = Some(value.to_string()),
            ("server", "socket") => parsed.socket_path = Some(PathBuf::from(value)),
            _ => {}
        }
    }

    parsed
}

async fn is_server_reachable(socket_path: &Path) -> bool {
    match HerdrClient::connect(socket_path).await {
        Ok(mut client) => client.ping().await.is_ok(),
        Err(_) => false,
    }
}

fn env_non_empty(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_herdr_status_output_windows_path() {
        let sample = r#"client:
  version: 0.9.3
  channel: stable
  protocol: 22
  endpoint_protocol_generation: 1

server:
  status: not running
  socket: C:\Users\bilam\AppData\Roaming\herdr\herdr.sock

update:
  restart_needed: no
  server_binary_stale: no
"#;

        let parsed = parse_status_output(sample);
        assert_eq!(parsed.client_version.as_deref(), Some("0.9.3"));
        assert_eq!(parsed.client_channel.as_deref(), Some("stable"));
        assert_eq!(parsed.client_protocol, Some(22));
        assert_eq!(parsed.server_status.as_deref(), Some("not running"));
        assert_eq!(
            parsed.socket_path,
            Some(PathBuf::from(
                r"C:\Users\bilam\AppData\Roaming\herdr\herdr.sock"
            ))
        );
    }

    #[test]
    fn parses_herdr_status_output_unix_path() {
        let sample = r#"client:
  version: 0.9.3
  protocol: 22

server:
  status: running
  socket: /run/user/1000/herdr/herdr.sock
"#;

        let parsed = parse_status_output(sample);
        assert_eq!(parsed.server_status.as_deref(), Some("running"));
        assert_eq!(
            parsed.socket_path,
            Some(PathBuf::from("/run/user/1000/herdr/herdr.sock"))
        );
    }
}
