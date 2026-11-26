use std::path::Path;

use crate::error::{HerdrError, Result};

/// Cross-platform newline-delimited local IPC transport for Herdr.
///
/// - On Unix, Herdr listens on an `AF_UNIX` stream socket (e.g. `$XDG_RUNTIME_DIR/herdr/herdr.sock`),
///   connected directly via `tokio::net::UnixStream`.
/// - On Windows, Herdr 0.9.3 writes a `<pid>:<timestamp>` marker file at the configured socket path
///   (e.g. `%APPDATA%\herdr\herdr.sock`) and listens on a Windows Named Pipe at `\\.\pipe\<socket_path>`,
///   connected natively via `tokio::net::windows::named_pipe::ClientOptions`.
pub struct LineTransport {
    inner: PlatformTransport,
}

impl LineTransport {
    /// Connects to a local Herdr endpoint at `path`.
    pub async fn connect(path: &Path) -> Result<Self> {
        let inner = PlatformTransport::connect(path).await?;
        Ok(Self { inner })
    }

    /// Sends a single JSON line followed by `\n` and flushes the stream.
    pub async fn send_line(&mut self, line: &str) -> Result<()> {
        self.inner.send_line(line).await
    }

    /// Reads the next newline-delimited message without trailing `\r` or `\n`.
    /// Returns `Ok(None)` on clean EOF.
    pub async fn recv_line(&mut self) -> Result<Option<String>> {
        self.inner.recv_line().await
    }
}

/// Converts a Herdr socket path into the Windows Named Pipe path (`\\.\pipe\<path>`).
///
/// If `path` already begins with `\\.\pipe\` or `\\?\pipe\`, it is returned unchanged.
pub fn to_windows_pipe_name(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with(r"\\.\pipe\") || lower.starts_with(r"\\?\pipe\") {
        raw.into_owned()
    } else {
        format!(r"\\.\pipe\{raw}")
    }
}

#[cfg(unix)]
struct PlatformTransport {
    reader: tokio::io::BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: tokio::net::unix::OwnedWriteHalf,
}

#[cfg(unix)]
impl PlatformTransport {
    async fn connect(path: &Path) -> Result<Self> {
        let stream = tokio::net::UnixStream::connect(path)
            .await
            .map_err(|source| HerdrError::ConnectionFailed {
                path: path.to_path_buf(),
                source,
            })?;
        let (read_half, write_half) = stream.into_split();
        Ok(Self {
            reader: tokio::io::BufReader::new(read_half),
            writer: write_half,
        })
    }

    async fn send_line(&mut self, line: &str) -> Result<()> {
        use tokio::io::AsyncWriteExt;

        let mut payload = Vec::with_capacity(line.len() + 1);
        payload.extend_from_slice(line.as_bytes());
        payload.push(b'\n');
        self.writer.write_all(&payload).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn recv_line(&mut self) -> Result<Option<String>> {
        use tokio::io::AsyncBufReadExt;

        let mut buf = String::new();
        let bytes = self.reader.read_line(&mut buf).await?;
        if bytes == 0 {
            return Ok(None);
        }
        while buf.ends_with('\n') || buf.ends_with('\r') {
            buf.pop();
        }
        Ok(Some(buf))
    }
}

#[cfg(windows)]
struct PlatformTransport {
    reader:
        tokio::io::BufReader<tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>>,
    writer: tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>,
}

#[cfg(windows)]
impl PlatformTransport {
    async fn connect(path: &Path) -> Result<Self> {
        use std::time::Duration;
        use tokio::net::windows::named_pipe::ClientOptions;

        const ERROR_PIPE_BUSY: i32 = 231;
        const MAX_BUSY_RETRIES: u32 = 20;

        let pipe_name = to_windows_pipe_name(path);
        let mut attempt = 0;

        let client = loop {
            match ClientOptions::new().open(&pipe_name) {
                Ok(client) => break client,
                Err(err)
                    if err.raw_os_error() == Some(ERROR_PIPE_BUSY)
                        && attempt < MAX_BUSY_RETRIES =>
                {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(25)).await;
                }
                Err(source) => {
                    return Err(HerdrError::ConnectionFailed {
                        path: path.to_path_buf(),
                        source,
                    });
                }
            }
        };

        let (read_half, write_half) = tokio::io::split(client);
        Ok(Self {
            reader: tokio::io::BufReader::new(read_half),
            writer: write_half,
        })
    }

    async fn send_line(&mut self, line: &str) -> Result<()> {
        use tokio::io::AsyncWriteExt;

        let mut payload = Vec::with_capacity(line.len() + 1);
        payload.extend_from_slice(line.as_bytes());
        payload.push(b'\n');
        self.writer.write_all(&payload).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn recv_line(&mut self) -> Result<Option<String>> {
        use tokio::io::AsyncBufReadExt;

        let mut buf = String::new();
        let bytes = self.reader.read_line(&mut buf).await?;
        if bytes == 0 {
            return Ok(None);
        }
        while buf.ends_with('\n') || buf.ends_with('\r') {
            buf.pop();
        }
        Ok(Some(buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_socket_path_to_windows_named_pipe() {
        let path = Path::new(r"C:\Users\bilam\AppData\Roaming\herdr\herdr.sock");
        assert_eq!(
            to_windows_pipe_name(path),
            r"\\.\pipe\C:\Users\bilam\AppData\Roaming\herdr\herdr.sock"
        );
    }

    #[test]
    fn preserves_explicit_windows_named_pipe_path() {
        let path = Path::new(r"\\.\pipe\custom-herdr");
        assert_eq!(to_windows_pipe_name(path), r"\\.\pipe\custom-herdr");
    }
}
