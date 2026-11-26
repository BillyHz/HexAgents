import { invoke } from "@tauri-apps/api/core";
import type {
  CancelRunRequest,
  CommandError,
  DaemonHandshake,
  LiveAgentDto,
  OpenWorkspaceRequest,
  ReadTerminalRequest,
  Run,
  RuntimeSnapshot,
  SubmitPromptRequest,
  TerminalOutputDto,
  Workspace,
} from "../types/protocol";

export interface HexAgentsClient {
  readonly mode: "tauri" | "preview";
  daemonHandshake(): Promise<DaemonHandshake>;
  getRuntimeSnapshot(): Promise<RuntimeSnapshot>;
  openWorkspace(request: OpenWorkspaceRequest): Promise<Workspace>;
  listAgents(): Promise<LiveAgentDto[]>;
  submitPrompt(request: SubmitPromptRequest): Promise<Run>;
  cancelRun(request: CancelRunRequest): Promise<Run>;
  readTerminalOutput(request: ReadTerminalRequest): Promise<TerminalOutputDto>;
}

export function isTauriRuntime(): boolean {
  return (
    typeof window !== "undefined" &&
    "__TAURI_INTERNALS__" in (window as unknown as Record<string, unknown>)
  );
}

export function formatCommandError(error: unknown): string {
  if (typeof error === "string") {
    return error;
  }
  if (error && typeof error === "object") {
    const candidate = error as Partial<CommandError> & { message?: unknown };
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return `[${candidate.code}] ${candidate.message}`;
    }
    if (typeof candidate.message === "string") {
      return candidate.message;
    }
  }
  return "Unexpected daemon communication error.";
}

/**
 * Production Tauri IPC bridge consuming the 7 constrained Rust commands
 * declared in `apps/desktop/src-tauri/src/commands.rs`.
 */
export function createTauriHexAgentsClient(): HexAgentsClient {
  return {
    mode: "tauri",
    daemonHandshake: () => invoke<DaemonHandshake>("daemon_handshake"),
    getRuntimeSnapshot: () => invoke<RuntimeSnapshot>("get_runtime_snapshot"),
    openWorkspace: (request) => invoke<Workspace>("open_workspace", { request }),
    listAgents: () => invoke<LiveAgentDto[]>("list_agents"),
    submitPrompt: (request) => invoke<Run>("submit_prompt", { request }),
    cancelRun: (request) => invoke<Run>("cancel_run", { request }),
    readTerminalOutput: (request) =>
      invoke<TerminalOutputDto>("read_terminal_output", { request }),
  };
}

/**
 * Safe in-memory fallback client for non-Tauri environments (browser dev preview).
 */
export function createPreviewHexAgentsClient(): HexAgentsClient {
  const now = new Date().toISOString();
  let eventSeq = 3;
  let runCounter = 2;

  const state: RuntimeSnapshot = {
    protocol_version: 1,
    generated_at: now,
    db_ready: true,
    herdr_reachable: true,
    workspaces: [
      {
        id: "ws-hexagents",
        name: "HexAgents",
        root_path: "/repos/HexAgents",
        branch: "feat/m2-desktop-vertical-slice",
        herdr_workspace_id: "herdr-ws-1",
        created_at: now,
        updated_at: now,
      },
    ],
    runs: [
      {
        id: "run-101",
        task_id: null,
        workspace_id: "ws-hexagents",
        agent_key: "claude",
        status: "running",
        prompt: "Audit protocol DTO serialization and verify forward compatibility.",
        started_at: now,
        finished_at: null,
        error_message: null,
      },
    ],
    sessions: [
      {
        id: "sess-101",
        run_id: "run-101",
        agent_key: "claude",
        pane_id: "pane-claude-1",
        session_ref: null,
        state: "working",
        capabilities: {
          interactive_pty: true,
          structured_events: true,
          state_reporting: true,
          session_resume: true,
          approval_detection: true,
          headless_execution: true,
          subagents: true,
        },
        started_at: now,
        updated_at: now,
      },
    ],
    agents: [
      {
        agent_key: "claude",
        display_name: "Claude Code",
        pane_id: "pane-claude-1",
        workspace_id: "ws-hexagents",
        state: "working",
        capabilities: {
          interactive_pty: true,
          structured_events: true,
          state_reporting: true,
          session_resume: true,
          approval_detection: true,
          headless_execution: true,
          subagents: true,
        },
        title: "Protocol DTO audit",
        cwd: "/repos/HexAgents",
        live: true,
      },
      {
        agent_key: "codex",
        display_name: "Codex CLI",
        pane_id: "pane-codex-2",
        workspace_id: "ws-hexagents",
        state: "blocked",
        capabilities: {
          interactive_pty: true,
          structured_events: true,
          state_reporting: true,
          session_resume: true,
          approval_detection: true,
          headless_execution: true,
          subagents: false,
        },
        title: "Waiting for shell approval",
        cwd: "/repos/HexAgents",
        live: true,
      },
      {
        agent_key: "opencode",
        display_name: "OpenCode",
        pane_id: null,
        workspace_id: null,
        state: "idle",
        capabilities: {
          interactive_pty: true,
          structured_events: true,
          state_reporting: true,
          session_resume: true,
          approval_detection: false,
          headless_execution: true,
          subagents: false,
        },
        title: null,
        cwd: null,
        live: false,
      },
    ],
    blocked_agents: [
      {
        agent_key: "codex",
        display_name: "Codex CLI",
        pane_id: "pane-codex-2",
        workspace_id: "ws-hexagents",
        run_id: null,
        reason: "Command approval requested in terminal pane",
        observed_at: now,
      },
    ],
    recent_events: [
      {
        id: "evt-3",
        seq: 3,
        workspace_id: "ws-hexagents",
        run_id: "run-101",
        session_id: "sess-101",
        kind: "agent.blocked",
        payload_json: JSON.stringify({ agent_key: "codex", pane_id: "pane-codex-2" }),
        timestamp: now,
      },
      {
        id: "evt-2",
        seq: 2,
        workspace_id: "ws-hexagents",
        run_id: "run-101",
        session_id: "sess-101",
        kind: "run.started",
        payload_json: JSON.stringify({ agent_key: "claude" }),
        timestamp: now,
      },
      {
        id: "evt-1",
        seq: 1,
        workspace_id: "ws-hexagents",
        run_id: null,
        session_id: null,
        kind: "workspace.opened",
        payload_json: JSON.stringify({ name: "HexAgents", path: "/repos/HexAgents" }),
        timestamp: now,
      },
    ],
  };

  return {
    mode: "preview",
    async daemonHandshake() {
      return {
        server_version: "0.1.0-preview",
        protocol_version: 1,
        capabilities: ["snapshot", "workspace.open", "run.submit_prompt", "run.cancel", "terminal.read"],
        db_ready: state.db_ready,
        herdr_reachable: state.herdr_reachable,
      };
    },
    async getRuntimeSnapshot() {
      return structuredClone({
        ...state,
        generated_at: new Date().toISOString(),
      });
    },
    async openWorkspace(request) {
      const path = request.path.trim();
      const name =
        request.name?.trim() ||
        path.split(/[\\/]/).filter(Boolean).pop() ||
        "Workspace";
      const existing = state.workspaces.find((w) => w.root_path === path);
      if (existing) {
        return structuredClone(existing);
      }
      const ts = new Date().toISOString();
      const workspace: Workspace = {
        id: `ws-${Date.now()}`,
        name,
        root_path: path,
        branch: "main",
        herdr_workspace_id: null,
        created_at: ts,
        updated_at: ts,
      };
      state.workspaces.unshift(workspace);
      eventSeq += 1;
      state.recent_events.unshift({
        id: `evt-${eventSeq}`,
        seq: eventSeq,
        workspace_id: workspace.id,
        run_id: null,
        session_id: null,
        kind: "workspace.opened",
        payload_json: JSON.stringify({ name, path }),
        timestamp: ts,
      });
      return structuredClone(workspace);
    },
    async listAgents() {
      return structuredClone(state.agents);
    },
    async submitPrompt(request) {
      const ts = new Date().toISOString();
      const ws =
        state.workspaces.find((w) => w.root_path === request.workspace_path) ??
        state.workspaces[0];
      const run: Run = {
        id: `run-${100 + runCounter++}`,
        task_id: null,
        workspace_id: ws ? ws.id : "ws-preview",
        agent_key: request.agent_key,
        status: "running",
        prompt: request.prompt.replace(/ghp_[A-Za-z0-9]+/g, "[REDACTED]"),
        started_at: ts,
        finished_at: null,
        error_message: null,
      };
      state.runs.unshift(run);
      eventSeq += 1;
      state.recent_events.unshift({
        id: `evt-${eventSeq}`,
        seq: eventSeq,
        workspace_id: run.workspace_id,
        run_id: run.id,
        session_id: null,
        kind: "run.started",
        payload_json: JSON.stringify({ agent_key: run.agent_key }),
        timestamp: ts,
      });
      return structuredClone(run);
    },
    async cancelRun(request) {
      const target = state.runs.find((r) => r.id === request.run_id);
      if (!target) {
        throw { code: "not_found", message: `Run ${request.run_id} not found` } satisfies CommandError;
      }
      const ts = new Date().toISOString();
      target.status = "cancelled";
      target.finished_at = ts;
      eventSeq += 1;
      state.recent_events.unshift({
        id: `evt-${eventSeq}`,
        seq: eventSeq,
        workspace_id: target.workspace_id,
        run_id: target.id,
        session_id: null,
        kind: "run.cancelled",
        payload_json: JSON.stringify({ reason: request.reason ?? "Cancelled by operator" }),
        timestamp: ts,
      });
      return structuredClone(target);
    },
    async readTerminalOutput(request) {
      return {
        pane_id: request.pane_id,
        text: [
          `$ herdr pane ${request.pane_id} --tail ${request.lines ?? 80}`,
          "Running cargo test --workspace ...",
          "Using token [REDACTED] from local environment",
          "test result: ok. 42 passed; 0 failed",
        ].join("\n"),
        redacted: true,
      };
    },
  };
}

export function createDefaultHexAgentsClient(): HexAgentsClient {
  return isTauriRuntime()
    ? createTauriHexAgentsClient()
    : createPreviewHexAgentsClient();
}
