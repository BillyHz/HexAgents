import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { App } from "./App";
import type { HexAgentsClient } from "./api/hexagents";
import type {
  DaemonHandshake,
  RuntimeSnapshot,
  TerminalOutputDto,
} from "./types/protocol";

function makeHandshake(overrides: Partial<DaemonHandshake> = {}): DaemonHandshake {
  return {
    server_version: "0.1.0",
    protocol_version: 1,
    capabilities: ["snapshot", "run.submit_prompt", "run.cancel", "terminal.read"],
    db_ready: true,
    herdr_reachable: true,
    ...overrides,
  };
}

function makeSnapshot(overrides: Partial<RuntimeSnapshot> = {}): RuntimeSnapshot {
  const ts = "2026-11-26T20:00:00Z";
  return {
    protocol_version: 1,
    generated_at: ts,
    db_ready: true,
    herdr_reachable: true,
    workspaces: [
      {
        id: "ws-1",
        name: "HexAgents",
        root_path: "/repos/HexAgents",
        branch: "feat/m2",
        herdr_workspace_id: "herdr-ws-1",
        created_at: ts,
        updated_at: ts,
      },
    ],
    runs: [
      {
        id: "run-1",
        task_id: null,
        workspace_id: "ws-1",
        agent_key: "claude",
        status: "running",
        prompt: "Verify protocol tests",
        started_at: ts,
        finished_at: null,
        error_message: null,
      },
    ],
    sessions: [
      {
        id: "sess-1",
        run_id: "run-1",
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
        started_at: ts,
        updated_at: ts,
      },
    ],
    agents: [
      {
        agent_key: "claude",
        display_name: "Claude Code",
        pane_id: "pane-claude-1",
        workspace_id: "ws-1",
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
        title: "Running tests",
        cwd: "/repos/HexAgents",
        live: true,
      },
      {
        agent_key: "codex",
        display_name: "Codex CLI",
        pane_id: "pane-codex-2",
        workspace_id: "ws-1",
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
        title: "Awaiting confirmation",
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
      {
        agent_key: "cursor",
        display_name: "Cursor Agent",
        pane_id: "pane-cursor-3",
        workspace_id: "ws-1",
        state: "failed",
        capabilities: {
          interactive_pty: true,
          structured_events: false,
          state_reporting: true,
          session_resume: false,
          approval_detection: false,
          headless_execution: true,
          subagents: false,
        },
        title: "Exited with error",
        cwd: "/repos/HexAgents",
        live: true,
      },
      {
        agent_key: "custom-agent",
        display_name: "Unknown (custom-agent)",
        pane_id: null,
        workspace_id: null,
        state: "unknown",
        capabilities: {
          interactive_pty: true,
          structured_events: false,
          state_reporting: false,
          session_resume: false,
          approval_detection: false,
          headless_execution: false,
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
        workspace_id: "ws-1",
        run_id: null,
        reason: "Waiting for shell command approval",
        observed_at: ts,
      },
    ],
    recent_events: [
      {
        id: "evt-1",
        seq: 1,
        workspace_id: "ws-1",
        run_id: "run-1",
        session_id: "sess-1",
        kind: "run.started",
        payload_json: "{\"agent_key\":\"claude\"}",
        timestamp: ts,
      },
    ],
    ...overrides,
  };
}

function createStubClient(
  initialSnapshot: RuntimeSnapshot = makeSnapshot(),
  terminalOutput: TerminalOutputDto = {
    pane_id: "pane-claude-1",
    text: "cargo test --workspace\ntoken=[REDACTED]\ntest result: ok.",
    redacted: true,
  },
) {
  let snapshot = structuredClone(initialSnapshot);

  const client: HexAgentsClient = {
    mode: "tauri",
    daemonHandshake: vi.fn(async () => makeHandshake()),
    getRuntimeSnapshot: vi.fn(async () => structuredClone(snapshot)),
    openWorkspace: vi.fn(async (req) => {
      const ws = {
        id: "ws-2",
        name: req.name ?? "NewRepo",
        root_path: req.path,
        branch: "main",
        herdr_workspace_id: null,
        created_at: "2026-11-26T20:01:00Z",
        updated_at: "2026-11-26T20:01:00Z",
      };
      snapshot = {
        ...snapshot,
        workspaces: [ws, ...snapshot.workspaces],
      };
      return ws;
    }),
    listAgents: vi.fn(async () => structuredClone(snapshot.agents)),
    submitPrompt: vi.fn(async (req) => {
      const run = {
        id: "run-2",
        task_id: null,
        workspace_id: "ws-1",
        agent_key: req.agent_key,
        status: "running" as const,
        prompt: req.prompt,
        started_at: "2026-11-26T20:02:00Z",
        finished_at: null,
        error_message: null,
      };
      snapshot = {
        ...snapshot,
        runs: [run, ...snapshot.runs],
      };
      return run;
    }),
    cancelRun: vi.fn(async (req) => {
      const updated = snapshot.runs.map((r) =>
        r.id === req.run_id
          ? { ...r, status: "cancelled" as const, finished_at: "2026-11-26T20:03:00Z" }
          : r,
      );
      snapshot = { ...snapshot, runs: updated };
      return updated.find((r) => r.id === req.run_id)!;
    }),
    readTerminalOutput: vi.fn(async (req) => ({
      ...terminalOutput,
      pane_id: req.pane_id,
    })),
  };

  return client;
}

describe("HexAgents Desktop Workbench (M2 Vertical Slice)", () => {
  it("renders workspaces, all agent state badges, honest capabilities, runs, and activity stream (S2)", async () => {
    const client = createStubClient();
    render(<App client={client} pollIntervalMs={0} />);

    // Workspaces
    expect(await screen.findByText("/repos/HexAgents")).toBeInTheDocument();

    // Agents and explicit state badges (working, blocked, idle, failed, unknown)
    const agentsSection = screen.getByRole("region", { name: "Agents" });
    expect(within(agentsSection).getByLabelText("Status: working")).toBeInTheDocument();
    expect(within(agentsSection).getByLabelText("Status: blocked")).toBeInTheDocument();
    expect(within(agentsSection).getByLabelText("Status: idle")).toBeInTheDocument();
    expect(within(agentsSection).getByLabelText("Status: failed")).toBeInTheDocument();
    expect(within(agentsSection).getByLabelText("Status: unknown")).toBeInTheDocument();

    // Honest capability pills
    const claudeCaps = within(agentsSection).getByLabelText("Claude Code capabilities");
    expect(within(claudeCaps).getByText("Subagents")).not.toHaveClass(
      "capability-pill--unsupported",
    );
    const unknownCaps = within(agentsSection).getByLabelText(
      "Unknown (custom-agent) capabilities",
    );
    expect(within(unknownCaps).getByText("Subagents")).toHaveClass(
      "capability-pill--unsupported",
    );

    // Runs & Activity Stream
    expect(screen.getByText("Verify protocol tests")).toBeInTheDocument();
    expect(screen.getByText("#1 run.started")).toBeInTheDocument();
  });

  it("surfaces blocked-agent alert banner with no-auto-approval policy and pane inspection (S4)", async () => {
    const user = userEvent.setup();
    const client = createStubClient();
    render(<App client={client} pollIntervalMs={0} />);

    const alert = await screen.findByRole("alert", {
      name: "Blocked agent notifications",
    });
    expect(alert).toHaveTextContent("1 agent blocked — human review required");
    expect(alert).toHaveTextContent("HexAgents never auto-approves blocked agents");
    expect(alert).toHaveTextContent("Waiting for shell command approval");

    await user.click(within(alert).getByRole("button", { name: "Inspect pane" }));
    await waitFor(() => {
      expect(client.readTerminalOutput).toHaveBeenCalledWith({
        pane_id: "pane-codex-2",
        lines: 120,
      });
    });
  });

  it("renders live terminal output with redacted security badge (S3)", async () => {
    const client = createStubClient();
    render(<App client={client} pollIntervalMs={0} />);

    const terminalRegion = await screen.findByLabelText(
      "Terminal output for pane-claude-1",
    );
    expect(terminalRegion).toHaveTextContent("token=[REDACTED]");
    expect(
      screen.getByLabelText("Sensitive values redacted"),
    ).toHaveTextContent("Redacted");
  });

  it("validates and submits safe prompts and supports cancelling active runs (S5)", async () => {
    const user = userEvent.setup();
    const client = createStubClient();
    render(<App client={client} pollIntervalMs={0} />);

    await screen.findByText("/repos/HexAgents");

    // Empty prompt validation
    await user.click(screen.getByRole("button", { name: "Submit prompt" }));
    expect(screen.getByText("Prompt cannot be empty.")).toBeInTheDocument();
    expect(client.submitPrompt).not.toHaveBeenCalled();

    // Valid prompt submission
    const promptInput = screen.getByLabelText("Prompt text");
    await user.type(promptInput, "Run clippy on crates/protocol");
    await user.click(screen.getByRole("button", { name: "Submit prompt" }));

    await waitFor(() => {
      expect(client.submitPrompt).toHaveBeenCalledWith({
        workspace_path: "/repos/HexAgents",
        agent_key: "claude",
        prompt: "Run clippy on crates/protocol",
        pane_id: null,
      });
    });
    expect(
      await screen.findByText("Run clippy on crates/protocol"),
    ).toBeInTheDocument();

    // Cancel running task
    const cancelButtons = screen.getAllByRole("button", { name: "Cancel run" });
    await user.click(cancelButtons[0]);

    await waitFor(() => {
      expect(client.cancelRun).toHaveBeenCalledWith({
        run_id: "run-2",
        reason: "Cancelled from desktop workbench",
      });
    });
    expect(await screen.findByLabelText("Status: cancelled")).toBeInTheDocument();
  });

  it("restores UI state after reconnecting to the daemon (S6)", async () => {
    const user = userEvent.setup();
    const restoredSnapshot = makeSnapshot({
      workspaces: [
        {
          id: "ws-restored",
          name: "RestoredRepo",
          root_path: "/repos/RestoredRepo",
          branch: "main",
          herdr_workspace_id: null,
          created_at: "2026-11-26T20:10:00Z",
          updated_at: "2026-11-26T20:10:00Z",
        },
      ],
    });

    let online = false;
    const client: HexAgentsClient = {
      mode: "tauri",
      daemonHandshake: vi.fn(async () => {
        if (!online) {
          throw { code: "runtime_unavailable", message: "Daemon socket offline" };
        }
        return makeHandshake();
      }),
      getRuntimeSnapshot: vi.fn(async () => {
        if (!online) {
          throw { code: "runtime_unavailable", message: "Daemon socket offline" };
        }
        return restoredSnapshot;
      }),
      openWorkspace: vi.fn(),
      listAgents: vi.fn(),
      submitPrompt: vi.fn(),
      cancelRun: vi.fn(),
      readTerminalOutput: vi.fn(async (req) => ({
        pane_id: req.pane_id,
        text: "Reconnected terminal stream ok",
        redacted: true,
      })),
    };

    render(<App client={client} pollIntervalMs={0} />);

    // Initially offline
    expect(
      await screen.findByText(/Daemon connection lost: \[runtime_unavailable\] Daemon socket offline/),
    ).toBeInTheDocument();

    // Daemon comes back online and user clicks Reconnect
    online = true;
    await user.click(screen.getByRole("button", { name: "Reconnect daemon" }));

    expect(await screen.findByText("RestoredRepo")).toBeInTheDocument();
    expect(
      screen.queryByText(/Daemon connection lost/),
    ).not.toBeInTheDocument();
    expect(
      await screen.findByText("Reconnected terminal stream ok"),
    ).toBeInTheDocument();
  });
});
