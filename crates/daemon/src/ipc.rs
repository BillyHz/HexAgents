use std::path::{Path, PathBuf};
use std::sync::Arc;

use hexagents_domain::{Run, Workspace};
use hexagents_protocol::{
    CancelRunRequest, DaemonHandshake, LiveAgentDto, OpenWorkspaceRequest, ReadTerminalRequest,
    RequestEnvelope, ResponseEnvelope, RuntimeSnapshot, SubmitPromptRequest, TerminalOutputDto,
    error_codes, methods,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::watch;

use crate::error::{DaemonError, Result};
use crate::service::HexAgentsService;

/// Converts a filesystem endpoint path into a Windows Named Pipe path (`\\.\pipe\<path>`).
///
/// If `path` already starts with `\\.\pipe\` or `\\?\pipe\`, it is returned unchanged.
pub fn to_windows_pipe_name(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with(r"\\.\pipe\") || lower.starts_with(r"\\?\pipe\") {
        raw.into_owned()
    } else {
        format!(r"\\.\pipe\{raw}")
    }
}

/// Handle to a running [`DaemonServer`] that supports graceful shutdown.
pub struct DaemonServerHandle {
    endpoint: PathBuf,
    shutdown_tx: watch::Sender<bool>,
    join_handle: tokio::task::JoinHandle<()>,
}

impl DaemonServerHandle {
    /// Returns the local socket or named pipe endpoint path this server is bound to.
    pub fn endpoint(&self) -> &Path {
        &self.endpoint
    }

    /// Signals the server accept loop to stop and waits for it to exit cleanly.
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.join_handle.await;
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&self.endpoint);
        }
    }
}

/// Cross-platform local IPC server exposing [`HexAgentsService`] over newline-delimited JSON.
///
/// - On Unix: `tokio::net::UnixListener` (`AF_UNIX` stream socket).
/// - On Windows: `tokio::net::windows::named_pipe::ServerOptions` (Named Pipe).
pub struct DaemonServer;

impl DaemonServer {
    /// Binds the local IPC endpoint and spawns the background accept loop.
    pub async fn start(
        endpoint: impl Into<PathBuf>,
        service: Arc<HexAgentsService>,
    ) -> Result<DaemonServerHandle> {
        let endpoint = endpoint.into();
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        #[cfg(unix)]
        let join_handle = {
            if let Some(parent) = endpoint.parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            if endpoint.exists() {
                let _ = std::fs::remove_file(&endpoint);
            }
            let listener = tokio::net::UnixListener::bind(&endpoint)?;
            tokio::spawn(run_unix_accept_loop(listener, service, shutdown_rx))
        };

        #[cfg(windows)]
        let join_handle = {
            use tokio::net::windows::named_pipe::ServerOptions;

            let pipe_name = to_windows_pipe_name(&endpoint);
            let first_server = ServerOptions::new()
                .first_pipe_instance(true)
                .create(&pipe_name)?;
            tokio::spawn(run_windows_accept_loop(
                pipe_name,
                first_server,
                service,
                shutdown_rx,
            ))
        };

        Ok(DaemonServerHandle {
            endpoint,
            shutdown_tx,
            join_handle,
        })
    }
}

#[cfg(unix)]
async fn run_unix_accept_loop(
    listener: tokio::net::UnixListener,
    service: Arc<HexAgentsService>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let svc = Arc::clone(&service);
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, svc).await;
                        });
                    }
                    Err(_) => break,
                }
            }
        }
    }
}

#[cfg(windows)]
async fn run_windows_accept_loop(
    pipe_name: String,
    mut server: tokio::net::windows::named_pipe::NamedPipeServer,
    service: Arc<HexAgentsService>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    use tokio::net::windows::named_pipe::ServerOptions;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            connected = server.connect() => {
                if connected.is_err() {
                    break;
                }

                let connected_client = server;
                match ServerOptions::new().create(&pipe_name) {
                    Ok(next_server) => {
                        server = next_server;
                    }
                    Err(_) => {
                        let svc = Arc::clone(&service);
                        let _ = handle_connection(connected_client, svc).await;
                        break;
                    }
                }

                let svc = Arc::clone(&service);
                tokio::spawn(async move {
                    let _ = handle_connection(connected_client, svc).await;
                });
            }
        }
    }
}

async fn handle_connection<S>(stream: S, service: Arc<HexAgentsService>) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (read_half, mut write_half) = tokio::io::split(stream);
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();

    loop {
        line.clear();
        let bytes = reader.read_line(&mut line).await?;
        if bytes == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<RequestEnvelope>(trimmed) {
            Ok(req) => dispatch_request(&service, req).await,
            Err(err) => ResponseEnvelope::error(
                "",
                error_codes::INVALID_REQUEST,
                format!("malformed request envelope: {err}"),
            ),
        };

        let mut encoded = serde_json::to_string(&response)?;
        encoded.push('\n');
        write_half.write_all(encoded.as_bytes()).await?;
        write_half.flush().await?;
    }

    Ok(())
}

async fn dispatch_request(service: &HexAgentsService, req: RequestEnvelope) -> ResponseEnvelope {
    let id = req.id;

    let result: Result<serde_json::Value> = match req.method.as_str() {
        methods::HANDSHAKE => service
            .handshake()
            .await
            .and_then(|v| Ok(serde_json::to_value(v)?)),
        methods::SNAPSHOT => service
            .snapshot()
            .await
            .and_then(|v| Ok(serde_json::to_value(v)?)),
        methods::OPEN_WORKSPACE => match serde_json::from_value::<OpenWorkspaceRequest>(req.params)
        {
            Ok(params) => service
                .open_workspace(params)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?)),
            Err(err) => Err(DaemonError::Json(err)),
        },
        methods::LIST_AGENTS => service
            .list_agents()
            .await
            .and_then(|v| Ok(serde_json::to_value(v)?)),
        methods::SUBMIT_PROMPT => match serde_json::from_value::<SubmitPromptRequest>(req.params) {
            Ok(params) => service
                .submit_prompt(params)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?)),
            Err(err) => Err(DaemonError::Json(err)),
        },
        methods::CANCEL_RUN => match serde_json::from_value::<CancelRunRequest>(req.params) {
            Ok(params) => service
                .cancel_run(params)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?)),
            Err(err) => Err(DaemonError::Json(err)),
        },
        methods::READ_TERMINAL => match serde_json::from_value::<ReadTerminalRequest>(req.params) {
            Ok(params) => service
                .read_terminal(params)
                .await
                .and_then(|v| Ok(serde_json::to_value(v)?)),
            Err(err) => Err(DaemonError::Json(err)),
        },
        unknown => {
            return ResponseEnvelope::error(
                id,
                error_codes::METHOD_NOT_FOUND,
                format!("unsupported daemon method '{unknown}'"),
            );
        }
    };

    match result {
        Ok(val) => ResponseEnvelope::ok(id, val),
        Err(err) => ResponseEnvelope::error(id, err.protocol_code(), err.to_string()),
    }
}

/// Async client for communicating with a local [`DaemonServer`] over newline-delimited JSON.
pub struct DaemonClient {
    transport: ClientTransport,
    next_id: u64,
}

impl DaemonClient {
    /// Connects to a local HexAgents daemon at `endpoint`.
    pub async fn connect(endpoint: impl AsRef<Path>) -> Result<Self> {
        let transport = ClientTransport::connect(endpoint.as_ref()).await?;
        Ok(Self {
            transport,
            next_id: 1,
        })
    }

    /// Sends a raw RPC method call and returns the raw `ResponseEnvelope`.
    pub async fn call_envelope<P: Serialize>(
        &mut self,
        method: &str,
        params: P,
    ) -> Result<ResponseEnvelope> {
        let id = format!("req-{}", self.next_id);
        self.next_id += 1;

        let req = RequestEnvelope::new(id, method, serde_json::to_value(params)?);
        let line = serde_json::to_string(&req)?;
        self.transport.send_line(&line).await?;

        let raw_resp =
            self.transport.recv_line().await?.ok_or_else(|| {
                DaemonError::RuntimeUnavailable("daemon connection closed".into())
            })?;
        Ok(serde_json::from_str(&raw_resp)?)
    }

    /// Sends a typed RPC call and deserializes the `Ok` payload or maps `Error` into [`DaemonError::Remote`].
    pub async fn call_typed<P: Serialize, R: DeserializeOwned>(
        &mut self,
        method: &str,
        params: P,
    ) -> Result<R> {
        match self.call_envelope(method, params).await? {
            ResponseEnvelope::Ok { result, .. } => Ok(serde_json::from_value(result)?),
            ResponseEnvelope::Error { code, message, .. } => {
                Err(DaemonError::Remote { code, message })
            }
        }
    }

    /// Calls `daemon.handshake`.
    pub async fn handshake(&mut self) -> Result<DaemonHandshake> {
        self.call_typed(methods::HANDSHAKE, serde_json::json!({}))
            .await
    }

    /// Calls `runtime.snapshot`.
    pub async fn snapshot(&mut self) -> Result<RuntimeSnapshot> {
        self.call_typed(methods::SNAPSHOT, serde_json::json!({}))
            .await
    }

    /// Calls `workspace.open`.
    pub async fn open_workspace(&mut self, req: OpenWorkspaceRequest) -> Result<Workspace> {
        self.call_typed(methods::OPEN_WORKSPACE, req).await
    }

    /// Calls `agent.list`.
    pub async fn list_agents(&mut self) -> Result<Vec<LiveAgentDto>> {
        self.call_typed(methods::LIST_AGENTS, serde_json::json!({}))
            .await
    }

    /// Calls `run.submit_prompt`.
    pub async fn submit_prompt(&mut self, req: SubmitPromptRequest) -> Result<Run> {
        self.call_typed(methods::SUBMIT_PROMPT, req).await
    }

    /// Calls `run.cancel`.
    pub async fn cancel_run(&mut self, req: CancelRunRequest) -> Result<Run> {
        self.call_typed(methods::CANCEL_RUN, req).await
    }

    /// Calls `terminal.read`.
    pub async fn read_terminal(&mut self, req: ReadTerminalRequest) -> Result<TerminalOutputDto> {
        self.call_typed(methods::READ_TERMINAL, req).await
    }
}

#[cfg(unix)]
struct ClientTransport {
    reader: BufReader<tokio::net::unix::OwnedReadHalf>,
    writer: tokio::net::unix::OwnedWriteHalf,
}

#[cfg(unix)]
impl ClientTransport {
    async fn connect(path: &Path) -> Result<Self> {
        let stream = tokio::net::UnixStream::connect(path).await?;
        let (read_half, write_half) = stream.into_split();
        Ok(Self {
            reader: BufReader::new(read_half),
            writer: write_half,
        })
    }

    async fn send_line(&mut self, line: &str) -> Result<()> {
        let mut payload = Vec::with_capacity(line.len() + 1);
        payload.extend_from_slice(line.as_bytes());
        payload.push(b'\n');
        self.writer.write_all(&payload).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn recv_line(&mut self) -> Result<Option<String>> {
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
struct ClientTransport {
    reader: BufReader<tokio::io::ReadHalf<tokio::net::windows::named_pipe::NamedPipeClient>>,
    writer: tokio::io::WriteHalf<tokio::net::windows::named_pipe::NamedPipeClient>,
}

#[cfg(windows)]
impl ClientTransport {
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
                Err(err) => return Err(DaemonError::Io(err)),
            }
        };

        let (read_half, write_half) = tokio::io::split(client);
        Ok(Self {
            reader: BufReader::new(read_half),
            writer: write_half,
        })
    }

    async fn send_line(&mut self, line: &str) -> Result<()> {
        let mut payload = Vec::with_capacity(line.len() + 1);
        payload.extend_from_slice(line.as_bytes());
        payload.push(b'\n');
        self.writer.write_all(&payload).await?;
        self.writer.flush().await?;
        Ok(())
    }

    async fn recv_line(&mut self) -> Result<Option<String>> {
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
