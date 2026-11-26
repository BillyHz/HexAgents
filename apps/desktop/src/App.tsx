import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  createDefaultHexAgentsClient,
  formatCommandError,
  type HexAgentsClient,
} from "./api/hexagents";
import { ActivityFeed } from "./components/ActivityFeed";
import { BlockedAlertBanner } from "./components/BlockedAlertBanner";
import { PromptComposer } from "./components/PromptComposer";
import { RunsPanel } from "./components/RunsPanel";
import { Sidebar } from "./components/Sidebar";
import { TerminalPanel } from "./components/TerminalPanel";
import { TopBar } from "./components/TopBar";
import type {
  DaemonHandshake,
  RuntimeSnapshot,
  TerminalOutputDto,
} from "./types/protocol";

export interface AppProps {
  client?: HexAgentsClient;
  pollIntervalMs?: number;
}

export function App({ client, pollIntervalMs = 5000 }: AppProps) {
  const api = useMemo(
    () => client ?? createDefaultHexAgentsClient(),
    [client],
  );

  const [theme, setTheme] = useState<"dark" | "light">("dark");
  const [handshake, setHandshake] = useState<DaemonHandshake | null>(null);
  const [snapshot, setSnapshot] = useState<RuntimeSnapshot | null>(null);
  const [connected, setConnected] = useState(false);
  const [reconnecting, setReconnecting] = useState(false);
  const [connectionError, setConnectionError] = useState<string | null>(null);

  const [selectedWorkspaceId, setSelectedWorkspaceId] = useState<string | null>(
    null,
  );
  const [selectedPaneId, setSelectedPaneId] = useState<string | null>(null);
  const [terminalOutput, setTerminalOutput] =
    useState<TerminalOutputDto | null>(null);
  const [terminalLoading, setTerminalLoading] = useState(false);
  const [terminalError, setTerminalError] = useState<string | null>(null);
  const [cancellingRunId, setCancellingRunId] = useState<string | null>(null);

  const mountedRef = useRef(true);
  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    document.documentElement.setAttribute("data-theme", theme);
  }, [theme]);

  const hydrateFromDaemon = useCallback(
    async (isManualReconnect = false) => {
      if (isManualReconnect) {
        setReconnecting(true);
      }
      try {
        const [hs, snap] = await Promise.all([
          api.daemonHandshake(),
          api.getRuntimeSnapshot(),
        ]);
        if (!mountedRef.current) return;

        setHandshake(hs);
        setSnapshot(snap);
        setConnected(true);
        setConnectionError(null);

        setSelectedWorkspaceId((prev) => {
          if (prev && snap.workspaces.some((w) => w.id === prev)) {
            return prev;
          }
          return snap.workspaces[0]?.id ?? null;
        });

        setSelectedPaneId((prev) => {
          const livePanes = collectPaneIds(snap);
          if (prev && livePanes.includes(prev)) {
            return prev;
          }
          return livePanes[0] ?? null;
        });
      } catch (err) {
        if (!mountedRef.current) return;
        setConnected(false);
        setConnectionError(formatCommandError(err));
      } finally {
        if (mountedRef.current && isManualReconnect) {
          setReconnecting(false);
        }
      }
    },
    [api],
  );

  useEffect(() => {
    void hydrateFromDaemon(false);
  }, [hydrateFromDaemon]);

  useEffect(() => {
    if (pollIntervalMs <= 0) return;
    const timer = window.setInterval(() => {
      void hydrateFromDaemon(false);
    }, pollIntervalMs);
    return () => window.clearInterval(timer);
  }, [hydrateFromDaemon, pollIntervalMs]);

  const fetchTerminal = useCallback(
    async (paneId: string) => {
      setTerminalLoading(true);
      setTerminalError(null);
      try {
        const output = await api.readTerminalOutput({
          pane_id: paneId,
          lines: 120,
        });
        if (!mountedRef.current) return;
        setTerminalOutput(output);
      } catch (err) {
        if (!mountedRef.current) return;
        setTerminalOutput(null);
        setTerminalError(formatCommandError(err));
      } finally {
        if (mountedRef.current) {
          setTerminalLoading(false);
        }
      }
    },
    [api],
  );

  useEffect(() => {
    if (!selectedPaneId || !connected) {
      return;
    }
    void fetchTerminal(selectedPaneId);
  }, [selectedPaneId, connected, fetchTerminal]);

  const availablePaneIds = useMemo(
    () => (snapshot ? collectPaneIds(snapshot) : []),
    [snapshot],
  );

  async function handleOpenWorkspace(path: string, name?: string) {
    try {
      const ws = await api.openWorkspace({ path, name: name ?? null });
      setSelectedWorkspaceId(ws.id);
      await hydrateFromDaemon(false);
    } catch (err) {
      throw new Error(formatCommandError(err));
    }
  }

  async function handleSubmitPrompt(params: {
    workspacePath: string;
    agentKey: string;
    prompt: string;
    paneId?: string | null;
  }) {
    try {
      await api.submitPrompt({
        workspace_path: params.workspacePath,
        agent_key: params.agentKey,
        prompt: params.prompt,
        pane_id: params.paneId ?? null,
      });
      await hydrateFromDaemon(false);
    } catch (err) {
      throw new Error(formatCommandError(err));
    }
  }

  async function handleCancelRun(runId: string) {
    setCancellingRunId(runId);
    try {
      await api.cancelRun({
        run_id: runId,
        reason: "Cancelled from desktop workbench",
      });
      await hydrateFromDaemon(false);
    } catch (err) {
      setConnectionError(formatCommandError(err));
    } finally {
      if (mountedRef.current) {
        setCancellingRunId(null);
      }
    }
  }

  const workspaces = snapshot?.workspaces ?? [];
  const agents = snapshot?.agents ?? [];
  const runs = snapshot?.runs ?? [];
  const sessions = snapshot?.sessions ?? [];
  const blockedAgents = snapshot?.blocked_agents ?? [];
  const recentEvents = snapshot?.recent_events ?? [];

  return (
    <div className="workbench-shell">
      <TopBar
        connected={connected}
        reconnecting={reconnecting}
        mode={api.mode}
        handshake={handshake}
        theme={theme}
        onReconnect={() => void hydrateFromDaemon(true)}
        onToggleTheme={() =>
          setTheme((prev) => (prev === "dark" ? "light" : "dark"))
        }
      />

      {!connected && connectionError && (
        <div className="banner-disconnected" role="alert">
          <span>Daemon connection lost: {connectionError}</span>
          <button
            type="button"
            className="btn btn--sm"
            onClick={() => void hydrateFromDaemon(true)}
            disabled={reconnecting}
          >
            Retry connection
          </button>
        </div>
      )}

      <BlockedAlertBanner
        blockedAgents={blockedAgents}
        onInspectPane={(paneId) => setSelectedPaneId(paneId)}
      />

      <div className="workbench-grid">
        <Sidebar
          workspaces={workspaces}
          selectedWorkspaceId={selectedWorkspaceId}
          onSelectWorkspace={setSelectedWorkspaceId}
          onOpenWorkspace={handleOpenWorkspace}
          agents={agents}
          selectedPaneId={selectedPaneId}
          onSelectPane={setSelectedPaneId}
        />

        <main className="main-pane" aria-label="Orchestration workspace">
          <PromptComposer
            workspaces={workspaces}
            agents={agents}
            selectedWorkspaceId={selectedWorkspaceId}
            disabled={!connected}
            onSubmitPrompt={handleSubmitPrompt}
          />

          <RunsPanel
            runs={runs}
            sessions={sessions}
            workspaces={workspaces}
            cancellingRunId={cancellingRunId}
            onCancelRun={(runId) => void handleCancelRun(runId)}
            onInspectPane={setSelectedPaneId}
          />

          <TerminalPanel
            paneId={selectedPaneId}
            availablePaneIds={availablePaneIds}
            output={terminalOutput}
            loading={terminalLoading}
            error={terminalError}
            onSelectPane={setSelectedPaneId}
            onRefresh={() => {
              if (selectedPaneId) {
                void fetchTerminal(selectedPaneId);
              }
            }}
          />
        </main>

        <ActivityFeed events={recentEvents} />
      </div>
    </div>
  );
}

function collectPaneIds(snapshot: RuntimeSnapshot): string[] {
  const seen = new Set<string>();
  for (const agent of snapshot.agents) {
    if (agent.pane_id) seen.add(agent.pane_id);
  }
  for (const session of snapshot.sessions) {
    if (session.pane_id) seen.add(session.pane_id);
  }
  for (const blocked of snapshot.blocked_agents) {
    if (blocked.pane_id) seen.add(blocked.pane_id);
  }
  return Array.from(seen);
}

export default App;
