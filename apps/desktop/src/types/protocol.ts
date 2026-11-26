/**
 * Strict TypeScript mirrors of `crates/domain` and `crates/protocol` DTOs.
 * Field names intentionally preserve Rust's exact snake_case wire format.
 */

export type KnownAgentState =
  | "discovered"
  | "starting"
  | "working"
  | "blocked"
  | "idle"
  | "completed"
  | "failed"
  | "cancelled"
  | "unknown";

/** Forward-compatible normalized agent state string (may hold unrecognized values). */
export type AgentState = KnownAgentState | (string & {});

export type RunStatus =
  | "pending"
  | "running"
  | "completed"
  | "failed"
  | "cancelled";

export interface AgentCapabilities {
  interactive_pty: boolean;
  structured_events: boolean;
  state_reporting: boolean;
  session_resume: boolean;
  approval_detection: boolean;
  headless_execution: boolean;
  subagents: boolean;
}

export interface Workspace {
  id: string;
  name: string;
  root_path: string;
  branch: string | null;
  herdr_workspace_id: string | null;
  created_at: string;
  updated_at: string;
}

export interface Run {
  id: string;
  task_id: string | null;
  workspace_id: string;
  agent_key: string;
  status: RunStatus;
  prompt: string;
  started_at: string;
  finished_at: string | null;
  error_message: string | null;
}

export interface AgentSession {
  id: string;
  run_id: string;
  agent_key: string;
  pane_id: string;
  session_ref: string | null;
  state: AgentState;
  capabilities: AgentCapabilities;
  started_at: string;
  updated_at: string;
}

export interface EventRecord {
  id: string;
  seq: number;
  workspace_id: string | null;
  run_id: string | null;
  session_id: string | null;
  kind: string;
  payload_json: string;
  timestamp: string;
}

export interface DaemonHandshake {
  server_version: string;
  protocol_version: number;
  capabilities: string[];
  db_ready: boolean;
  herdr_reachable: boolean;
}

export interface LiveAgentDto {
  agent_key: string;
  display_name: string;
  pane_id: string | null;
  workspace_id: string | null;
  state: AgentState;
  capabilities: AgentCapabilities;
  title: string | null;
  cwd: string | null;
  live: boolean;
}

export interface BlockedAgentDto {
  agent_key: string;
  display_name: string;
  pane_id: string;
  workspace_id: string | null;
  run_id: string | null;
  reason: string | null;
  observed_at: string;
}

export interface RuntimeSnapshot {
  protocol_version: number;
  generated_at: string;
  db_ready: boolean;
  herdr_reachable: boolean;
  workspaces: Workspace[];
  runs: Run[];
  sessions: AgentSession[];
  agents: LiveAgentDto[];
  blocked_agents: BlockedAgentDto[];
  recent_events: EventRecord[];
}

export interface OpenWorkspaceRequest {
  path: string;
  name?: string | null;
}

export interface SubmitPromptRequest {
  workspace_path: string;
  agent_key: string;
  prompt: string;
  pane_id?: string | null;
}

export interface CancelRunRequest {
  run_id: string;
  reason?: string | null;
}

export interface ReadTerminalRequest {
  pane_id: string;
  lines?: number | null;
}

export interface TerminalOutputDto {
  pane_id: string;
  text: string;
  redacted: boolean;
}

export interface CommandError {
  code: string;
  message: string;
}
