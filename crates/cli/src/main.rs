use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use chrono::{DateTime, Utc};
use clap::{Args, Parser, Subcommand, ValueEnum};
use herdr_client::{
    HerdrCliStatus, HerdrClient, HerdrDiscovery, HerdrError, HerdrEvent, PaneReadParams,
    PongResult, ReadFormat, ReadSource, Subscription, WorkspaceCreateParams,
};
use hexagents_adapter_claude::ClaudeAdapter;
use hexagents_adapter_codex::CodexAdapter;
use hexagents_adapter_cursor::CursorAdapter;
use hexagents_adapter_generic_cli::GenericCliAdapter;
use hexagents_adapter_opencode::OpenCodeAdapter;
use hexagents_agent_sdk::{
    AgentAdapter, ConformanceReport, render_compatibility_matrix, run_adapter_conformance_suite,
};
use hexagents_domain::{
    AdapterProfile, AgentCapabilities, AgentSession, AgentState, Artifact, ArtifactKind, Event,
    Run, RunStatus, Workspace, builtin_adapter_profiles, redact_json_string, redact_secrets,
    resolve_adapter_profile,
};
use hexagents_policy::{AuditFormat, PolicyError, export_audit_log, render_audit_log};
use hexagents_protocol::PROTOCOL_VERSION;
use hexagents_storage::{Storage, StorageError, StorageHealth, resolve_db_path};
use serde::Serialize;
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
enum CliError {
    #[error("{0}")]
    Herdr(#[from] HerdrError),

    #[error("{0}")]
    Storage(#[from] StorageError),

    #[error("{0}")]
    Domain(#[from] hexagents_domain::DomainError),

    #[error("{0}")]
    Policy(#[from] PolicyError),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("{0}")]
    Usage(String),
}

#[derive(Debug, Parser)]
#[command(
    name = "hexagents",
    version,
    about = "HexAgents CLI for local multi-agent orchestration and runtime inspection via Herdr"
)]
struct Cli {
    /// Override the Herdr local socket path (defaults to HEXAGENTS_HERDR_SOCKET or herdr status).
    #[arg(long, global = true)]
    socket: Option<PathBuf>,

    /// Override the SQLite database path (defaults to HEXAGENTS_DB_PATH or platform app data dir).
    #[arg(long, global = true)]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Check Herdr runtime status and SQLite WAL storage readiness.
    Doctor(DoctorArgs),
    /// Manage HexAgents workspaces persisted in SQLite.
    Workspace(WorkspaceArgs),
    /// Inspect registered adapters and live detected coding agents.
    Agent(AgentArgs),
    /// Execute a prompt against an agent via Herdr and persist run, session, events, and artifacts.
    Run(RunArgs),
    /// List persisted runs from SQLite.
    Runs(RunsArgs),
    /// Reconstruct and inspect a persisted run with its sessions, events, and artifacts.
    #[command(name = "run-show")]
    RunShow(RunShowArgs),
    /// List workspaces and panes from the live Herdr snapshot.
    Panes(PanesArgs),
    /// List live detected coding agents from Herdr (M0 compatibility command).
    Agents(AgentsArgs),
    /// Subscribe to live pane and agent-state events from Herdr.
    Watch(WatchArgs),
    /// Send text input (and optional Enter key) to a Herdr pane.
    Send(SendArgs),
    /// Read terminal output from a Herdr pane.
    Read(ReadArgs),
    /// Manage the local headless Herdr server.
    Server(ServerArgs),
    /// Run capability and conformance verification across all built-in adapters.
    Adapters(AdaptersArgs),
    /// Export redacted audit logs from durable SQLite storage.
    Audit(AuditArgs),
    /// Generate a redacted diagnostics bundle for troubleshooting.
    Diagnostics(DiagnosticsArgs),
}

#[derive(Debug, Args)]
struct DoctorArgs {
    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct WorkspaceArgs {
    #[command(subcommand)]
    command: WorkspaceCommands,
}

#[derive(Debug, Subcommand)]
enum WorkspaceCommands {
    /// Register or open a repository directory as a HexAgents workspace.
    Open(WorkspaceOpenArgs),
    /// List all registered HexAgents workspaces.
    List(WorkspaceListArgs),
}

#[derive(Debug, Args)]
struct WorkspaceOpenArgs {
    /// Path to the repository or project directory.
    path: PathBuf,

    /// Optional display name override (defaults to the directory name).
    #[arg(long)]
    name: Option<String>,

    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct WorkspaceListArgs {
    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct AgentArgs {
    #[command(subcommand)]
    command: AgentCommands,
}

#[derive(Debug, Subcommand)]
enum AgentCommands {
    /// List live detected agents and registered adapter capability profiles.
    List(AgentListArgs),
}

#[derive(Debug, Args)]
struct AgentListArgs {
    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct RunArgs {
    /// Target agent key (e.g. claude, codex, opencode, cursor, generic-cli).
    #[arg(long)]
    agent: String,

    /// Prompt text to deliver to the agent.
    #[arg(long)]
    prompt: String,

    /// Workspace directory path (defaults to current working directory).
    #[arg(long)]
    workspace: Option<PathBuf>,

    /// Target an existing Herdr pane ID instead of discovering or creating one.
    #[arg(long)]
    pane: Option<String>,

    /// Maximum seconds to observe output after sending the prompt.
    #[arg(long, default_value_t = 3)]
    timeout_secs: u64,

    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct RunsArgs {
    /// Maximum number of recent runs to list.
    #[arg(long, default_value_t = 25)]
    limit: usize,

    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct RunShowArgs {
    /// Persisted run ID to reconstruct.
    run_id: String,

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

#[derive(Debug, Args)]
struct AdaptersArgs {
    /// Output machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct AuditArgs {
    #[command(subcommand)]
    command: AuditCommands,
}

#[derive(Debug, Subcommand)]
enum AuditCommands {
    /// Export redacted runs, sessions, events, and artifacts as JSONL or JSON.
    Export(AuditExportArgs),
}

#[derive(Debug, Args)]
struct AuditExportArgs {
    /// Restrict export to a single run ID.
    #[arg(long)]
    run: Option<String>,

    /// Write output to a file path instead of stdout.
    #[arg(long)]
    output: Option<PathBuf>,

    /// Maximum number of recent runs to include when --run is omitted.
    #[arg(long, default_value_t = 50)]
    limit: usize,

    /// Output pretty JSON instead of JSONL.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct DiagnosticsArgs {
    /// Write diagnostics bundle to a file path instead of stdout.
    #[arg(long)]
    output: Option<PathBuf>,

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
    storage: Option<StorageHealth>,
    storage_error: Option<String>,
}

#[derive(Debug, Serialize)]
struct ServerStartReport {
    started: bool,
    socket_path: String,
    ping: PongResult,
}

#[derive(Debug, Serialize)]
struct WorkspaceOpenReport {
    workspace: Workspace,
    event_id: String,
    event_seq: i64,
}

#[derive(Debug, Serialize)]
struct LiveAgentEntry {
    pane_id: String,
    workspace_id: String,
    agent_key: String,
    display_name: String,
    state: AgentState,
    authorizes_auto_approval: bool,
    interactive_ready: bool,
    cwd: Option<String>,
    capabilities: AgentCapabilities,
}

#[derive(Debug, Serialize)]
struct AgentListReport {
    herdr_reachable: bool,
    herdr_error: Option<String>,
    live_agents: Vec<LiveAgentEntry>,
    adapters: Vec<AdapterProfile>,
}

#[derive(Debug, Serialize)]
struct RunReport {
    run: Run,
    workspace: Workspace,
    session: Option<AgentSession>,
    event_count: usize,
    artifact_count: usize,
    output_preview: Option<String>,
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

async fn run(cli: Cli) -> Result<(), CliError> {
    let discovery = HerdrDiscovery::from_env();
    let db_path = resolve_db_path(cli.db);

    match cli.command {
        Commands::Doctor(args) => cmd_doctor(&discovery, cli.socket, db_path, args).await,
        Commands::Workspace(args) => match args.command {
            WorkspaceCommands::Open(open_args) => {
                cmd_workspace_open(&discovery, cli.socket, db_path, open_args).await
            }
            WorkspaceCommands::List(list_args) => cmd_workspace_list(db_path, list_args),
        },
        Commands::Agent(args) => match args.command {
            AgentCommands::List(list_args) => {
                cmd_agent_list(&discovery, cli.socket, list_args).await
            }
        },
        Commands::Run(args) => cmd_run(&discovery, cli.socket, db_path, args).await,
        Commands::Runs(args) => cmd_runs(db_path, args),
        Commands::RunShow(args) => cmd_run_show(db_path, args),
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
        Commands::Adapters(args) => cmd_adapters(args),
        Commands::Audit(args) => match args.command {
            AuditCommands::Export(export_args) => cmd_audit_export(db_path, export_args),
        },
        Commands::Diagnostics(args) => cmd_diagnostics(&discovery, cli.socket, db_path, args).await,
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

async fn detect_git_branch(dir: &Path) -> Option<String> {
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if branch.is_empty() {
        None
    } else {
        Some(branch)
    }
}

fn canonicalize_workspace_dir(path: &Path) -> Result<PathBuf, CliError> {
    if !path.exists() {
        return Err(CliError::Usage(format!(
            "workspace path '{}' does not exist",
            path.display()
        )));
    }
    if !path.is_dir() {
        return Err(CliError::Usage(format!(
            "workspace path '{}' is not a directory",
            path.display()
        )));
    }
    Ok(std::fs::canonicalize(path)?)
}

fn normalize_path_display(path: &Path) -> String {
    let raw = path.display().to_string();
    // Strip Windows extended-length path prefix `\\?\` for clean user-facing display.
    raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
}

fn default_workspace_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("workspace")
        .to_string()
}

async fn cmd_doctor(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    db_path: PathBuf,
    args: DoctorArgs,
) -> Result<(), CliError> {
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

    let (storage, storage_error) = match Storage::open(&db_path) {
        Ok(store) => match store.health_check() {
            Ok(health) => (Some(health), None),
            Err(err) => (None, Some(err.to_string())),
        },
        Err(err) => (None, Some(err.to_string())),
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
        storage,
        storage_error,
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

    match (&report.storage, &report.storage_error) {
        (Some(health), _) => println!(
            "SQLite storage: {} (ready={}, journal_mode={}, foreign_keys={}, schema_v{})",
            health.db_path,
            health.ready,
            health.journal_mode,
            health.foreign_keys,
            health.schema_version
        ),
        (None, Some(err)) => println!("SQLite storage: unavailable ({err})"),
        (None, None) => println!("SQLite storage: unavailable"),
    }

    Ok(())
}

async fn cmd_workspace_open(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    db_path: PathBuf,
    args: WorkspaceOpenArgs,
) -> Result<(), CliError> {
    let canonical = canonicalize_workspace_dir(&args.path)?;
    let root_path = normalize_path_display(&canonical);
    let name = args
        .name
        .unwrap_or_else(|| default_workspace_name(&canonical));
    let branch = detect_git_branch(&canonical).await;

    // Best-effort association with a matching live Herdr workspace if Herdr is reachable.
    let herdr_workspace_id = match connect_client(discovery, socket_override).await {
        Ok(mut client) => match client.snapshot().await {
            Ok(snapshot) => {
                // Match either by pane cwd or by workspace label.
                snapshot
                    .panes
                    .iter()
                    .find(|p| {
                        p.foreground_cwd.as_deref() == Some(root_path.as_str())
                            || p.cwd.as_deref() == Some(root_path.as_str())
                    })
                    .map(|p| p.workspace_id.clone())
                    .or_else(|| {
                        snapshot
                            .workspaces
                            .iter()
                            .find(|w| w.label.eq_ignore_ascii_case(&name))
                            .map(|w| w.workspace_id.clone())
                    })
            }
            Err(_) => None,
        },
        Err(_) => None,
    };

    let mut storage = Storage::open(&db_path)?;
    let candidate = Workspace::new(name, root_path, branch, herdr_workspace_id);
    let workspace = storage.upsert_workspace(&candidate)?;

    let event = Event::new(
        Some(workspace.id.clone()),
        None,
        None,
        "workspace.opened",
        &json!({
            "workspace_id": workspace.id,
            "name": workspace.name,
            "root_path": workspace.root_path,
            "branch": workspace.branch,
            "herdr_workspace_id": workspace.herdr_workspace_id,
        }),
    );
    let stored_event = storage.append_event(&event)?;

    let report = WorkspaceOpenReport {
        workspace,
        event_id: stored_event.id,
        event_seq: stored_event.seq,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!(
        "Opened workspace: {} ({})",
        report.workspace.name, report.workspace.id
    );
    println!("  path: {}", report.workspace.root_path);
    println!(
        "  branch: {}",
        report.workspace.branch.as_deref().unwrap_or("-")
    );
    println!(
        "  herdr_workspace_id: {}",
        report
            .workspace
            .herdr_workspace_id
            .as_deref()
            .unwrap_or("<none>")
    );
    println!("  event: {} (seq={})", report.event_id, report.event_seq);

    Ok(())
}

fn cmd_workspace_list(db_path: PathBuf, args: WorkspaceListArgs) -> Result<(), CliError> {
    let storage = Storage::open(&db_path)?;
    let workspaces = storage.list_workspaces()?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&workspaces)?);
        return Ok(());
    }

    if workspaces.is_empty() {
        println!("No workspaces registered.");
        return Ok(());
    }

    println!("Registered workspaces ({}):", workspaces.len());
    for ws in &workspaces {
        println!(
            "  {}  name={:?}  branch={}  herdr={}  path={}",
            ws.id,
            ws.name,
            ws.branch.as_deref().unwrap_or("-"),
            ws.herdr_workspace_id.as_deref().unwrap_or("-"),
            ws.root_path
        );
    }

    Ok(())
}

async fn cmd_agent_list(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: AgentListArgs,
) -> Result<(), CliError> {
    let adapters = builtin_adapter_profiles();

    let (herdr_reachable, herdr_error, live_agents) =
        match connect_client(discovery, socket_override).await {
            Ok(mut client) => match client.list_agents().await {
                Ok(agents) => {
                    let mapped = agents
                        .into_iter()
                        .map(|a| {
                            let raw_key = a
                                .agent
                                .as_deref()
                                .or(a.display_agent.as_deref())
                                .or(a.name.as_deref())
                                .unwrap_or("unknown");
                            let profile = resolve_adapter_profile(raw_key);
                            let state = AgentState::parse_normalized(a.agent_status.as_str());
                            let auto_approval = state.authorizes_auto_approval();
                            LiveAgentEntry {
                                pane_id: a.pane_id,
                                workspace_id: a.workspace_id,
                                agent_key: profile.agent_key,
                                display_name: a.display_agent.unwrap_or(profile.display_name),
                                state,
                                authorizes_auto_approval: auto_approval,
                                interactive_ready: a.interactive_ready,
                                cwd: a.foreground_cwd.or(a.cwd),
                                capabilities: profile.capabilities,
                            }
                        })
                        .collect();
                    (true, None, mapped)
                }
                Err(err) => (false, Some(err.to_string()), Vec::new()),
            },
            Err(err) => (false, Some(err.to_string()), Vec::new()),
        };

    let report = AgentListReport {
        herdr_reachable,
        herdr_error,
        live_agents,
        adapters,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    if report.herdr_reachable {
        println!("Live detected agents ({}):", report.live_agents.len());
        if report.live_agents.is_empty() {
            println!("  (none)");
        } else {
            for agent in &report.live_agents {
                println!(
                    "  pane={}  ws={}  agent={}  state={}  ready={}  pty={} events={} resume={} approvals={}",
                    agent.pane_id,
                    agent.workspace_id,
                    agent.agent_key,
                    agent.state,
                    agent.interactive_ready,
                    agent.capabilities.interactive_pty,
                    agent.capabilities.structured_events,
                    agent.capabilities.session_resume,
                    agent.capabilities.approval_detection
                );
            }
        }
    } else {
        println!(
            "Live detected agents: unavailable (Herdr unreachable: {})",
            report.herdr_error.as_deref().unwrap_or("unknown error")
        );
    }

    println!(
        "\nRegistered adapter capability profiles ({}):",
        report.adapters.len()
    );
    for adapter in &report.adapters {
        let c = &adapter.capabilities;
        println!(
            "  {:<12} ({})  pty={} events={} state={} resume={} approvals={} headless={} subagents={}",
            adapter.agent_key,
            adapter.display_name,
            c.interactive_pty,
            c.structured_events,
            c.state_reporting,
            c.session_resume,
            c.approval_detection,
            c.headless_execution,
            c.subagents
        );
    }

    Ok(())
}

async fn cmd_run(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    db_path: PathBuf,
    args: RunArgs,
) -> Result<(), CliError> {
    let workspace_dir = match args.workspace {
        Some(path) => canonicalize_workspace_dir(&path)?,
        None => canonicalize_workspace_dir(&std::env::current_dir()?)?,
    };
    let root_path = normalize_path_display(&workspace_dir);
    let ws_name = default_workspace_name(&workspace_dir);
    let branch = detect_git_branch(&workspace_dir).await;
    let profile = resolve_adapter_profile(&args.agent);

    let mut storage = Storage::open(&db_path)?;
    let workspace = storage.upsert_workspace(&Workspace::new(ws_name, root_path, branch, None))?;

    let run = storage.create_run(&Run::new(
        &workspace.id,
        None,
        &profile.agent_key,
        &args.prompt,
    ))?;

    storage.append_event(&Event::new(
        Some(workspace.id.clone()),
        Some(run.id.clone()),
        None,
        "run.started",
        &json!({
            "run_id": run.id,
            "agent_key": profile.agent_key,
            "known_adapter": profile.known,
            "capabilities": profile.capabilities,
            "workspace_id": workspace.id,
        }),
    ))?;

    // Connect to Herdr; on failure, persist durable failure state before returning error.
    let mut client = match connect_client(discovery, socket_override).await {
        Ok(client) => client,
        Err(err) => {
            let msg = format!("failed to connect to Herdr runtime: {err}");
            record_run_failure(&mut storage, &workspace.id, &run.id, None, &msg)?;
            return Err(CliError::Herdr(err));
        }
    };

    // Resolve target pane: explicit --pane, existing matching pane, or create a new Herdr workspace.
    let pane_id = match resolve_or_create_pane(
        &mut client,
        &workspace,
        &profile.agent_key,
        args.pane,
    )
    .await
    {
        Ok(pane_id) => pane_id,
        Err(err) => {
            let msg = format!("failed to resolve or create Herdr pane: {err}");
            record_run_failure(&mut storage, &workspace.id, &run.id, None, &msg)?;
            return Err(CliError::Herdr(err));
        }
    };

    let mut session =
        AgentSession::new(&run.id, &profile.agent_key, &pane_id, profile.capabilities);
    storage.upsert_agent_session(&session)?;

    storage.append_event(&Event::new(
        Some(workspace.id.clone()),
        Some(run.id.clone()),
        Some(session.id.clone()),
        "session.starting",
        &json!({
            "session_id": session.id,
            "pane_id": session.pane_id,
            "state": session.state,
        }),
    ))?;

    // Send prompt + Enter to the target pane.
    if let Err(err) = client
        .send_input(
            pane_id.clone(),
            Some(args.prompt.clone()),
            Some(vec!["Enter".to_string()]),
        )
        .await
    {
        let msg = format!("failed to send prompt to pane '{pane_id}': {err}");
        if let Ok(failed_state) = session.state.transition_to(AgentState::Failed) {
            session.state = failed_state;
            session.updated_at = Utc::now();
            let _ = storage.upsert_agent_session(&session);
        }
        record_run_failure(
            &mut storage,
            &workspace.id,
            &run.id,
            Some(session.id.clone()),
            &msg,
        )?;
        return Err(CliError::Herdr(err));
    }

    session.state = session.state.transition_to(AgentState::Working)?;
    session.updated_at = Utc::now();
    storage.upsert_agent_session(&session)?;

    storage.append_event(&Event::new(
        Some(workspace.id.clone()),
        Some(run.id.clone()),
        Some(session.id.clone()),
        "prompt.sent",
        &json!({
            "pane_id": pane_id,
            "prompt": args.prompt,
        }),
    ))?;
    storage.append_event(&Event::new(
        Some(workspace.id.clone()),
        Some(run.id.clone()),
        Some(session.id.clone()),
        "session.state_changed",
        &json!({
            "state": session.state,
            "authorizes_auto_approval": session.state.authorizes_auto_approval(),
        }),
    ))?;

    // Observe pane output up to timeout_secs.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(args.timeout_secs.min(300));
    let mut observed_output = String::new();
    let mut final_observed_state: Option<AgentState> = None;

    loop {
        if let Ok(read) = client
            .read_pane_output(PaneReadParams::recent_text(pane_id.clone(), Some(200)))
            .await
        {
            observed_output = read.text;
        }

        if let Ok(agents) = client.list_agents().await
            && let Some(live) = agents.into_iter().find(|a| a.pane_id == pane_id)
        {
            let normalized = AgentState::parse_normalized(live.agent_status.as_str());
            if matches!(
                normalized,
                AgentState::Completed | AgentState::Idle | AgentState::Blocked | AgentState::Failed
            ) {
                final_observed_state = Some(normalized);
                break;
            }
        }

        if tokio::time::Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    // Persist redacted terminal output artifact.
    let artifact =
        storage.add_artifact(&Artifact::new(&run.id, ArtifactKind::Log, observed_output))?;
    storage.append_event(&Event::new(
        Some(workspace.id.clone()),
        Some(run.id.clone()),
        Some(session.id.clone()),
        "artifact.saved",
        &json!({
            "artifact_id": artifact.id,
            "kind": artifact.kind,
            "bytes": artifact.content.len(),
        }),
    ))?;

    let target_session_state = final_observed_state.unwrap_or(AgentState::Completed);
    if session.state.can_transition_to(&target_session_state) {
        session.state = session.state.transition_to(target_session_state)?;
        session.updated_at = Utc::now();
        storage.upsert_agent_session(&session)?;
    }

    let final_run_status = match session.state {
        AgentState::Failed => RunStatus::Failed,
        AgentState::Cancelled => RunStatus::Cancelled,
        _ => RunStatus::Completed,
    };

    storage.update_run_status(&run.id, final_run_status, Some(Utc::now()), None)?;
    storage.append_event(&Event::new(
        Some(workspace.id.clone()),
        Some(run.id.clone()),
        Some(session.id.clone()),
        "run.completed",
        &json!({
            "status": final_run_status,
            "session_state": session.state,
            "authorizes_auto_approval": session.state.authorizes_auto_approval(),
        }),
    ))?;

    let reconstructed = storage.reconstruct_run(&run.id)?;
    let preview = if artifact.content.is_empty() {
        None
    } else {
        Some(artifact.content)
    };

    let report = RunReport {
        run: reconstructed.run,
        workspace,
        session: reconstructed.sessions.into_iter().next(),
        event_count: reconstructed.events.len(),
        artifact_count: reconstructed.artifacts.len(),
        output_preview: preview,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }

    println!("Run {} ({})", report.run.id, report.run.status);
    println!(
        "  workspace: {} ({})",
        report.workspace.name, report.workspace.id
    );
    println!("  agent: {}", report.run.agent_key);
    if let Some(sess) = &report.session {
        println!("  pane: {}  session_state: {}", sess.pane_id, sess.state);
    }
    println!(
        "  events: {}  artifacts: {}",
        report.event_count, report.artifact_count
    );
    if let Some(out) = &report.output_preview {
        println!("\n--- Captured Output (redacted) ---\n{out}");
    }

    Ok(())
}

async fn resolve_or_create_pane(
    client: &mut HerdrClient,
    workspace: &Workspace,
    agent_key: &str,
    explicit_pane: Option<String>,
) -> Result<String, HerdrError> {
    if let Some(pane_id) = explicit_pane {
        return Ok(pane_id);
    }

    let snapshot = client.snapshot().await?;
    // Prefer an existing pane already running the requested agent in this workspace.
    if let Some(pane) = snapshot.panes.iter().find(|p| {
        let agent_matches = p
            .agent
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(agent_key));
        let cwd_matches = p.foreground_cwd.as_deref() == Some(workspace.root_path.as_str())
            || p.cwd.as_deref() == Some(workspace.root_path.as_str());
        agent_matches && cwd_matches
    }) {
        return Ok(pane.pane_id.clone());
    }

    // Otherwise create a fresh Herdr workspace for this repository path and use its root pane.
    let created = client
        .create_workspace(WorkspaceCreateParams {
            cwd: Some(workspace.root_path.clone()),
            label: Some(workspace.name.clone()),
            focus: false,
            ..Default::default()
        })
        .await?;
    Ok(created.root_pane.pane_id)
}

fn record_run_failure(
    storage: &mut Storage,
    workspace_id: &str,
    run_id: &str,
    session_id: Option<String>,
    message: &str,
) -> Result<(), StorageError> {
    storage.update_run_status(run_id, RunStatus::Failed, Some(Utc::now()), Some(message))?;
    storage.append_event(&Event::new(
        Some(workspace_id.to_string()),
        Some(run_id.to_string()),
        session_id,
        "run.failed",
        &json!({ "error": message }),
    ))?;
    Ok(())
}

fn cmd_runs(db_path: PathBuf, args: RunsArgs) -> Result<(), CliError> {
    let storage = Storage::open(&db_path)?;
    let runs = storage.list_runs(args.limit)?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&runs)?);
        return Ok(());
    }

    if runs.is_empty() {
        println!("No runs recorded.");
        return Ok(());
    }

    println!("Recorded runs ({}):", runs.len());
    for run in &runs {
        println!(
            "  {}  status={:<9}  agent={:<12}  started={}  ws={}",
            run.id,
            run.status,
            run.agent_key,
            run.started_at.to_rfc3339(),
            run.workspace_id
        );
    }

    Ok(())
}

fn cmd_run_show(db_path: PathBuf, args: RunShowArgs) -> Result<(), CliError> {
    let storage = Storage::open(&db_path)?;
    let reconstructed = storage.reconstruct_run(&args.run_id)?;

    if args.json {
        println!("{}", serde_json::to_string_pretty(&reconstructed)?);
        return Ok(());
    }

    println!(
        "Run: {} ({})",
        reconstructed.run.id, reconstructed.run.status
    );
    println!("  agent: {}", reconstructed.run.agent_key);
    println!("  workspace_id: {}", reconstructed.run.workspace_id);
    println!(
        "  started_at: {}",
        reconstructed.run.started_at.to_rfc3339()
    );
    if let Some(finished) = reconstructed.run.finished_at {
        println!("  finished_at: {}", finished.to_rfc3339());
    }
    if let Some(err) = &reconstructed.run.error_message {
        println!("  error: {err}");
    }
    println!("  prompt: {}", reconstructed.run.prompt);

    println!("\nSessions ({}):", reconstructed.sessions.len());
    for s in &reconstructed.sessions {
        println!(
            "  {}  pane={}  agent={}  state={}",
            s.id, s.pane_id, s.agent_key, s.state
        );
    }

    println!("\nEvents ({}):", reconstructed.events.len());
    for ev in &reconstructed.events {
        println!(
            "  #{}  [{}]  {}  {}",
            ev.seq,
            ev.timestamp.to_rfc3339(),
            ev.kind,
            ev.payload_json
        );
    }

    println!("\nArtifacts ({}):", reconstructed.artifacts.len());
    for art in &reconstructed.artifacts {
        println!(
            "  {}  kind={}  bytes={}",
            art.id,
            art.kind,
            art.content.len()
        );
    }

    Ok(())
}

async fn cmd_panes(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: PanesArgs,
) -> Result<(), CliError> {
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
) -> Result<(), CliError> {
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
) -> Result<(), CliError> {
    let mut client = connect_client(discovery, socket_override).await?;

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
) -> Result<(), CliError> {
    let mut client = connect_client(discovery, socket_override).await?;
    if args.enter {
        client
            .send_input(args.pane, Some(args.text), Some(vec!["Enter".to_string()]))
            .await?;
    } else {
        client.send_text(args.pane, args.text).await?;
    }
    Ok(())
}

async fn cmd_read(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    args: ReadArgs,
) -> Result<(), CliError> {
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
) -> Result<(), CliError> {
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

#[derive(Debug, Serialize)]
struct AdaptersConformanceSummary {
    all_passed: bool,
    adapter_count: usize,
    reports: Vec<ConformanceReport>,
}

fn builtin_adapters() -> Vec<Box<dyn AgentAdapter>> {
    vec![
        Box::new(ClaudeAdapter::new()),
        Box::new(CodexAdapter::new()),
        Box::new(OpenCodeAdapter::new()),
        Box::new(CursorAdapter::new()),
        Box::new(GenericCliAdapter::new()),
    ]
}

fn cmd_adapters(args: AdaptersArgs) -> Result<(), CliError> {
    let adapters = builtin_adapters();
    let reports: Vec<ConformanceReport> = adapters
        .iter()
        .map(|adapter| run_adapter_conformance_suite(adapter.as_ref()))
        .collect();
    let all_passed = reports.iter().all(|r| r.passed);

    let summary = AdaptersConformanceSummary {
        all_passed,
        adapter_count: reports.len(),
        reports,
    };

    if args.json {
        println!("{}", serde_json::to_string_pretty(&summary)?);
        return Ok(());
    }

    println!(
        "Built-in HexAgents adapters ({}, all_passed={}):\n",
        summary.adapter_count, summary.all_passed
    );
    print!("{}", render_compatibility_matrix(&summary.reports));
    Ok(())
}

fn write_output_or_stdout(content: &str, output: Option<&Path>) -> Result<(), CliError> {
    if let Some(path) = output {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, content)?;
    } else {
        println!("{content}");
    }
    Ok(())
}

fn cmd_audit_export(db_path: PathBuf, args: AuditExportArgs) -> Result<(), CliError> {
    let storage = Storage::open(&db_path)?;
    let export = export_audit_log(&storage, args.run.as_deref(), args.limit)?;
    let format = if args.json {
        AuditFormat::Json
    } else {
        AuditFormat::Jsonl
    };
    let rendered = render_audit_log(&export, format)?;
    write_output_or_stdout(&rendered, args.output.as_deref())
}

#[derive(Debug, Serialize)]
struct DiagnosticsBundle {
    generated_at: DateTime<Utc>,
    hexagents_version: String,
    protocol_version: u32,
    os: String,
    arch: String,
    rustc_version: Option<String>,
    herdr_binary: String,
    herdr_version: Option<String>,
    herdr_reachable: bool,
    herdr_error: Option<String>,
    storage: Option<StorageHealth>,
    storage_error: Option<String>,
    adapter_conformance_passed: bool,
    recent_events: Vec<Event>,
}

async fn detect_rustc_version() -> Option<String> {
    let output = tokio::process::Command::new("rustc")
        .arg("--version")
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

async fn cmd_diagnostics(
    discovery: &HerdrDiscovery,
    socket_override: Option<PathBuf>,
    db_path: PathBuf,
    args: DiagnosticsArgs,
) -> Result<(), CliError> {
    let rustc_version = detect_rustc_version().await;
    let herdr_version = discovery
        .binary_version()
        .await
        .ok()
        .map(|v| redact_secrets(&v));

    let socket_path = resolve_socket(discovery, socket_override).await.ok();
    let (herdr_reachable, herdr_error) = match &socket_path {
        Some(path) => match HerdrClient::connect(path).await {
            Ok(mut client) => match client.negotiate().await {
                Ok(_) => (true, None),
                Err(err) => (false, Some(redact_secrets(&err.to_string()))),
            },
            Err(err) => (false, Some(redact_secrets(&err.to_string()))),
        },
        None => (
            false,
            Some("unable to resolve Herdr socket path".to_string()),
        ),
    };

    let mut recent_events = Vec::new();
    let (storage, storage_error) = match Storage::open(&db_path) {
        Ok(store) => {
            let health = store.health_check();
            if let Ok(runs) = store.list_runs(10) {
                for run in runs {
                    if let Ok(events) = store.list_events_for_run(&run.id) {
                        for evt in events {
                            recent_events.push(Event {
                                payload_json: redact_json_string(&evt.payload_json),
                                ..evt
                            });
                        }
                    }
                }
            }
            recent_events.sort_by_key(|e| e.seq);
            if recent_events.len() > 50 {
                let start = recent_events.len() - 50;
                recent_events = recent_events.split_off(start);
            }
            match health {
                Ok(h) => (Some(h), None),
                Err(err) => (None, Some(redact_secrets(&err.to_string()))),
            }
        }
        Err(err) => (None, Some(redact_secrets(&err.to_string()))),
    };

    let adapter_conformance_passed = builtin_adapters()
        .iter()
        .all(|a| run_adapter_conformance_suite(a.as_ref()).passed);

    let bundle = DiagnosticsBundle {
        generated_at: Utc::now(),
        hexagents_version: env!("CARGO_PKG_VERSION").to_string(),
        protocol_version: PROTOCOL_VERSION,
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        rustc_version,
        herdr_binary: discovery.binary().to_string(),
        herdr_version,
        herdr_reachable,
        herdr_error,
        storage,
        storage_error,
        adapter_conformance_passed,
        recent_events,
    };

    if args.json || args.output.is_some() {
        let serialized = serde_json::to_string_pretty(&bundle)?;
        return write_output_or_stdout(&serialized, args.output.as_deref());
    }

    println!(
        "HexAgents Diagnostics (v{}, protocol v{})",
        bundle.hexagents_version, bundle.protocol_version
    );
    println!("  OS/Arch: {}/{}", bundle.os, bundle.arch);
    println!(
        "  Rustc: {}",
        bundle.rustc_version.as_deref().unwrap_or("unavailable")
    );
    println!(
        "  Herdr: reachable={} version={}",
        bundle.herdr_reachable,
        bundle.herdr_version.as_deref().unwrap_or("unavailable")
    );
    if let Some(health) = &bundle.storage {
        println!(
            "  SQLite WAL: ready={} journal_mode={} foreign_keys={} schema_v{}",
            health.ready, health.journal_mode, health.foreign_keys, health.schema_version
        );
    } else {
        println!(
            "  SQLite WAL: unavailable ({})",
            bundle.storage_error.as_deref().unwrap_or("unknown error")
        );
    }
    println!(
        "  Adapters conformance: {}",
        if bundle.adapter_conformance_passed {
            "PASS"
        } else {
            "FAIL"
        }
    );
    println!("  Recent redacted events: {}", bundle.recent_events.len());
    Ok(())
}
