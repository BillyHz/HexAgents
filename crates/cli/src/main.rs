use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use herdr_client::{
    HerdrCliStatus, HerdrClient, HerdrDiscovery, HerdrError, HerdrEvent, PaneReadParams,
    PongResult, ReadFormat, ReadSource, Subscription,
};
use serde::Serialize;

#[derive(Debug, Parser)]
#[command(
    name = "hexagents",
    version,
    about = "HexAgents CLI for local multi-agent runtime inspection and control via Herdr"
)]
struct Cli {
    /// Override the Herdr local socket path (defaults to HEXAGENTS_HERDR_SOCKET or herdr status).
    #[arg(long, global = true)]
    socket: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Check Herdr binary availability, socket path, and live server protocol status.
    Doctor(DoctorArgs),
    /// List workspaces and panes from the live Herdr snapshot.
    Panes(PanesArgs),
    /// List detected coding agents and their normalized states.
    Agents(AgentsArgs),
    /// Subscribe to live pane and agent-state events from Herdr.
    Watch(WatchArgs),
    /// Send text input (and optional Enter key) to a Herdr pane.
    Send(SendArgs),
    /// Read terminal output from a Herdr pane.
    Read(ReadArgs),
    /// Manage the local headless Herdr server.
    Server(ServerArgs),
}

#[derive(Debug, Args)]
struct DoctorArgs {
    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct PanesArgs {
    /// Filter panes to a single workspace ID.
    #[arg(long)]
    workspace: Option<String>,

    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct AgentsArgs {
    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct WatchArgs {
    /// Restrict per-pane status subscriptions to a single pane ID.
    #[arg(long)]
    pane: Option<String>,

    /// Stop automatically after receiving N events.
    #[arg(long)]
    limit: Option<usize>,

    /// Output one JSON object per event (NDJSON).
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct SendArgs {
    /// Target Herdr pane ID.
    #[arg(long)]
    pane: String,

    /// Literal text to send to the pane.
    #[arg(long)]
    text: String,

    /// Press Enter after sending the text.
    #[arg(long)]
    enter: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliReadSource {
    Visible,
    Recent,
    RecentUnwrapped,
    Detection,
}

impl From<CliReadSource> for ReadSource {
    fn from(value: CliReadSource) -> Self {
        match value {
            CliReadSource::Visible => ReadSource::Visible,
            CliReadSource::Recent => ReadSource::Recent,
            CliReadSource::RecentUnwrapped => ReadSource::RecentUnwrapped,
            CliReadSource::Detection => ReadSource::Detection,
        }
    }
}

#[derive(Debug, Args)]
struct ReadArgs {
    /// Target Herdr pane ID.
    #[arg(long)]
    pane: String,

    /// Maximum number of lines to return.
    #[arg(long)]
    lines: Option<u32>,

    /// Buffer source to read from.
    #[arg(long, value_enum, default_value_t = CliReadSource::Recent)]
    source: CliReadSource,

    /// Preserve ANSI escape codes instead of stripping them.
    #[arg(long)]
    raw_ansi: bool,
}

#[derive(Debug, Args)]
struct ServerArgs {
    #[command(subcommand)]
    command: ServerCommands,
}

#[derive(Debug, Subcommand)]
enum ServerCommands {
    /// Start a local headless Herdr server if one is not already running.
    Start(ServerStartArgs),
}

#[derive(Debug, Args)]
struct ServerStartArgs {
    /// Maximum milliseconds to wait for the Herdr socket to become reachable.
    #[arg(long, default_value_t = 5000)]
    timeout_ms: u64,

    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Serialize)]
struct DoctorReport {
    binary: String,
    binary_version: Option<String>,
    binary_error: Option<String>,
    cli_status: Option<HerdrCliStatus>,
    socket_path: Option<String>,
    server_reachable: bool,
    ping: Option<PongResult>,
    ping_error: Option<String>,
}

#[derive(Debug, Serialize)]
struct ServerStartReport {
    started: bool,
    socket_path: String,
    ping: PongResult,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();

    match run(cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), HerdrError> {
    let discovery = HerdrDiscovery::from_env();

    match cli.command {
        Commands::Doctor(args) => cmd_doctor(&discovery, cli.socket, args).await,
        Commands::Panes(args) => cmd_panes(&discovery, cli.socket, args).await,
        Commands::Agents(args) => cmd_agents(&discovery, cli.socket, args).await,
        Commands::Watch(args) => cmd_watch(&discovery, cli.socket, args).await,
        Commands::Send(args) => cmd_send(&discovery, cli.socket, args).await,
        Commands::Read(args) => cmd_read(&discovery, cli.socket, args).await,
        Commands::Server(args) => match args.command {
            ServerCommands::Start(start_args) => {
                cmd_server_start(&discovery, cli.socket, start_args).await
            }
        },
    }
}

async fn resolve_socket(
    discovery: &HerdrDiscovery,
    override_path: Option<PathBuf>,
) -> Result<PathBuf, HerdrError> {
    match override_path {
        Some(path) => Ok(path),
        None => discovery.resolve_socket_path().await,
    }
}

async fn connect_client(
    discovery: &HerdrDiscovery,
    override_path: Option<PathBuf>,
) -> Result<HerdrClient, HerdrError> {
    let socket = resolve_socket(discovery, override_path).await?;
    HerdrClient::connect(socket).await
}

async fn cmd_doctor(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: DoctorArgs,
) -> Result<(), HerdrError> {
    let (binary_version, binary_error) = match discovery.binary_version().await {
        Ok(version) => (Some(version), None),
        Err(err) => (None, Some(err.to_string())),
    };

    let cli_status = discovery.cli_status().await.ok();
    let socket_path = resolve_socket(discovery, socket_override).await.ok();

    let (server_reachable, ping, ping_error) = match &socket_path {
        Some(path) => match HerdrClient::connect(path).await {
            Ok(mut client) => match client.negotiate().await {
                Ok(pong) => (true, Some(pong), None),
                Err(err) => (false, None, Some(err.to_string())),
            },
            Err(err) => (false, None, Some(err.to_string())),
        },
        None => (
            false,
            None,
            Some("unable to resolve Herdr socket path".to_string()),
        ),
    };

    let report = DoctorReport {
        binary: discovery.binary().to_string(),
        binary_version,
        binary_error,
        cli_status,
        socket_path: socket_path.map(|p| p.display().to_string()),
        server_reachable,
        ping,
        ping_error,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!("Herdr binary: {}", report.binary);
    match (&report.binary_version, &report.binary_error) {
        (Some(ver), _) => println!("Binary version: {ver}"),
        (None, Some(err)) => println!("Binary version: unavailable ({err})"),
        (None, None) => println!("Binary version: unavailable"),
    }
    println!(
        "Socket path: {}",
        report.socket_path.as_deref().unwrap_or("<unresolved>")
    );
    if let Some(pong) = &report.ping {
        println!(
            "Server status: reachable (version {}, protocol {}, live_handoff={}, detached_daemon={})",
            pong.version,
            pong.protocol,
            pong.capabilities.live_handoff,
            pong.capabilities.detached_server_daemon,
        );
    } else {
        println!(
            "Server status: unreachable ({})",
            report.ping_error.as_deref().unwrap_or("unknown error")
        );
    }

    Ok(())
}

async fn cmd_panes(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: PanesArgs,
) -> Result<(), HerdrError> {
    let mut client = connect_client(discovery, socket_override).await?;
    let mut snapshot = client.snapshot().await?;

    if let Some(ws_filter) = &args.workspace {
        snapshot.workspaces.retain(|w| &w.workspace_id == ws_filter);
        snapshot.panes.retain(|p| &p.workspace_id == ws_filter);
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&snapshot)?);
        return Ok(());
    }

    if snapshot.workspaces.is_empty() && snapshot.panes.is_empty() {
        println!("No active workspaces or panes.");
        return Ok(());
    }

    println!("Workspaces ({}):", snapshot.workspaces.len());
    for ws in &snapshot.workspaces {
        let focus = if ws.focused { "*" } else { " " };
        println!(
            "  {focus} {}  #{}  label={:?}  tabs={}  panes={}  status={}",
            ws.workspace_id, ws.number, ws.label, ws.tab_count, ws.pane_count, ws.agent_status
        );
    }

    println!("\nPanes ({}):", snapshot.panes.len());
    for pane in &snapshot.panes {
        let focus = if pane.focused { "*" } else { " " };
        let agent = pane
            .display_agent
            .as_deref()
            .or(pane.agent.as_deref())
            .unwrap_or("-");
        let title = pane
            .title
            .as_deref()
            .or(pane.label.as_deref())
            .or(pane.terminal_title_stripped.as_deref())
            .unwrap_or("-");
        let cwd = pane
            .foreground_cwd
            .as_deref()
            .or(pane.cwd.as_deref())
            .unwrap_or("-");
        println!(
            "  {focus} {}  ws={}  status={}  agent={}  title={:?}  cwd={}",
            pane.pane_id, pane.workspace_id, pane.agent_status, agent, title, cwd
        );
    }

    Ok(())
}

async fn cmd_agents(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: AgentsArgs,
) -> Result<(), HerdrError> {
    let mut client = connect_client(discovery, socket_override).await?;
    let agents = client.list_agents().await?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&agents)?);
        return Ok(());
    }

    if agents.is_empty() {
        println!("No detected agents.");
        return Ok(());
    }

    println!("Detected agents ({}):", agents.len());
    for agent in &agents {
        let name = agent
            .display_agent
            .as_deref()
            .or(agent.agent.as_deref())
            .or(agent.name.as_deref())
            .unwrap_or("unknown");
        let cwd = agent
            .foreground_cwd
            .as_deref()
            .or(agent.cwd.as_deref())
            .unwrap_or("-");
        println!(
            "  pane={}  ws={}  agent={}  status={}  ready={}  cwd={}",
            agent.pane_id,
            agent.workspace_id,
            name,
            agent.agent_status,
            agent.interactive_ready,
            cwd
        );
    }

    Ok(())
}

async fn cmd_watch(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: WatchArgs,
) -> Result<(), HerdrError> {
    let mut client = connect_client(discovery, socket_override).await?;

    // Build subscriptions: global lifecycle events + per-pane agent status events.
    // Herdr protocol v22 requires a `pane_id` for `pane.agent_status_changed`.
    let mut subscriptions = Subscription::default_global_events();
    if let Some(pane_id) = args.pane {
        subscriptions.push(Subscription::PaneAgentStatusChanged { pane_id });
    } else if let Ok(snapshot) = client.snapshot().await {
        for pane in snapshot.panes {
            subscriptions.push(Subscription::PaneAgentStatusChanged {
                pane_id: pane.pane_id,
            });
        }
    }

    let mut stream = client.subscribe(subscriptions).await?;
    let mut seen: usize = 0;

    loop {
        if let Some(limit) = args.limit
            && seen >= limit
        {
            break;
        }

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                break;
            }
            next = stream.next_event() => {
                match next? {
                    Some(event) => {
                        if args.json {
                            println!("{}", serde_json::to_string(&event)?);
                        } else {
                            print_event(&event);
                        }
                        seen += 1;
                    }
                    None => break,
                }
            }
        }
    }

    Ok(())
}

fn print_event(event: &HerdrEvent) {
    match event {
        HerdrEvent::WorkspaceCreated { workspace } => {
            println!(
                "[workspace_created] id={} label={:?}",
                workspace.workspace_id, workspace.label
            );
        }
        HerdrEvent::WorkspaceUpdated { workspace } => {
            println!(
                "[workspace_updated] id={} status={}",
                workspace.workspace_id, workspace.agent_status
            );
        }
        HerdrEvent::WorkspaceClosed { workspace_id } => {
            println!("[workspace_closed] id={workspace_id}");
        }
        HerdrEvent::WorkspaceFocused { workspace_id } => {
            println!("[workspace_focused] id={workspace_id}");
        }
        HerdrEvent::PaneCreated { pane } => {
            println!(
                "[pane_created] pane={} ws={} status={}",
                pane.pane_id, pane.workspace_id, pane.agent_status
            );
        }
        HerdrEvent::PaneUpdated { pane } => {
            println!(
                "[pane_updated] pane={} ws={} status={}",
                pane.pane_id, pane.workspace_id, pane.agent_status
            );
        }
        HerdrEvent::PaneClosed {
            pane_id,
            workspace_id,
        } => {
            println!("[pane_closed] pane={pane_id} ws={workspace_id}");
        }
        HerdrEvent::PaneFocused {
            pane_id,
            workspace_id,
        } => {
            println!("[pane_focused] pane={pane_id} ws={workspace_id}");
        }
        HerdrEvent::PaneExited {
            pane_id,
            workspace_id,
        } => {
            println!("[pane_exited] pane={pane_id} ws={workspace_id}");
        }
        HerdrEvent::PaneOutputChanged(ev) => {
            println!(
                "[pane_output_changed] pane={} ws={} rev={}",
                ev.pane_id, ev.workspace_id, ev.revision
            );
        }
        HerdrEvent::PaneAgentDetected(ev) => {
            println!(
                "[pane_agent_detected] pane={} ws={} agent={} released={}",
                ev.pane_id,
                ev.workspace_id,
                ev.agent.as_deref().unwrap_or("-"),
                ev.released
            );
        }
        HerdrEvent::PaneAgentStatusChanged(ev) => {
            println!(
                "[pane_agent_status_changed] pane={} ws={} agent={} status={}",
                ev.pane_id,
                ev.workspace_id,
                ev.display_agent
                    .as_deref()
                    .or(ev.agent.as_deref())
                    .unwrap_or("-"),
                ev.agent_status
            );
        }
        HerdrEvent::PaneOutputMatched(ev) => {
            println!(
                "[pane_output_matched] pane={} ws={} rev={} line={:?}",
                ev.pane_id, ev.read.workspace_id, ev.read.revision, ev.matched_line
            );
        }
        HerdrEvent::Unknown { event, data } => {
            println!("[{event}] {data}");
        }
    }
}

async fn cmd_send(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: SendArgs,
) -> Result<(), HerdrError> {
    let mut client = connect_client(discovery, socket_override).await?;
    if args.enter {
        client
            .send_input(args.pane, Some(args.text), Some(vec!["Enter".to_string()]))
            .await
    } else {
        client.send_text(args.pane, args.text).await
    }
}

async fn cmd_read(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: ReadArgs,
) -> Result<(), HerdrError> {
    let mut client = connect_client(discovery, socket_override).await?;
    let params = PaneReadParams {
        pane_id: args.pane,
        source: args.source.into(),
        format: if args.raw_ansi {
            ReadFormat::Ansi
        } else {
            ReadFormat::Text
        },
        lines: args.lines,
        strip_ansi: !args.raw_ansi,
    };

    let output = client.read_pane_output(params).await?;
    print!("{}", output.text);
    if !output.text.ends_with('\n') {
        println!();
    }
    Ok(())
}

async fn cmd_server_start(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: ServerStartArgs,
) -> Result<(), HerdrError> {
    let socket = resolve_socket(discovery, socket_override).await?;
    let started = discovery
        .ensure_server_running(&socket, Duration::from_millis(args.timeout_ms))
        .await?;
    let mut client = HerdrClient::connect(&socket).await?;
    let ping = client.negotiate().await?;

    let report = ServerStartReport {
        started,
        socket_path: socket.display().to_string(),
        ping,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else if report.started {
        println!(
            "Started Herdr server at {} (version {}, protocol {}).",
            report.socket_path, report.ping.version, report.ping.protocol
        );
    } else {
        println!(
            "Herdr server already running at {} (version {}, protocol {}).",
            report.socket_path, report.ping.version, report.ping.protocol
        );
    }

    Ok(())
}
