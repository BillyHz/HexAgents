import type { AgentSession, Run, Workspace } from "../types/protocol";
import { StateBadge } from "./StateBadge";

export interface RunsPanelProps {
  runs: Run[];
  sessions: AgentSession[];
  workspaces: Workspace[];
  cancellingRunId: string | null;
  onCancelRun: (runId: string) => void;
  onInspectPane: (paneId: string) => void;
}

export function RunsPanel({
  runs,
  sessions,
  workspaces,
  cancellingRunId,
  onCancelRun,
  onInspectPane,
}: RunsPanelProps) {
  const workspaceById = new Map(workspaces.map((w) => [w.id, w]));
  const sessionByRunId = new Map(sessions.map((s) => [s.run_id, s]));

  return (
    <section className="runs-section" aria-labelledby="runs-heading">
      <div className="pane-header">
        <h2 id="runs-heading" className="pane-title">
          Runs &amp; Tasks
        </h2>
        <span className="pane-count">{runs.length}</span>
      </div>

      {runs.length === 0 ? (
        <p className="empty-state">
          No runs recorded yet. Submit a prompt above to start an observed run.
        </p>
      ) : (
        <ul className="list-reset">
          {runs.map((run) => {
            const ws = workspaceById.get(run.workspace_id);
            const session = sessionByRunId.get(run.id);
            const isCancellable =
              run.status === "running" || run.status === "pending";
            const isCancelling = cancellingRunId === run.id;

            return (
              <li key={run.id} className="run-row">
                <div className="run-main">
                  <div className="run-meta">
                    <StateBadge state={run.status} />
                    <span>{run.agent_key}</span>
                    <span>·</span>
                    <span>{ws ? ws.name : run.workspace_id}</span>
                    <span>·</span>
                    <span>{run.id}</span>
                  </div>
                  <p className="run-prompt">{run.prompt}</p>
                  {run.error_message && (
                    <p className="run-error" role="status">
                      {run.error_message}
                    </p>
                  )}
                </div>

                <div className="run-actions">
                  {session && (
                    <button
                      type="button"
                      className="btn btn--sm"
                      onClick={() => onInspectPane(session.pane_id)}
                    >
                      Terminal
                    </button>
                  )}
                  {isCancellable && (
                    <button
                      type="button"
                      className="btn btn--danger btn--sm"
                      disabled={isCancelling}
                      onClick={() => onCancelRun(run.id)}
                    >
                      {isCancelling ? "Cancelling..." : "Cancel run"}
                    </button>
                  )}
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}
