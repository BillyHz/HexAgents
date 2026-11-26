import { useState, type FormEvent } from "react";
import type {
  AgentCapabilities,
  LiveAgentDto,
  Workspace,
} from "../types/protocol";
import { StateBadge } from "./StateBadge";

export interface SidebarProps {
  workspaces: Workspace[];
  selectedWorkspaceId: string | null;
  onSelectWorkspace: (workspaceId: string) => void;
  onOpenWorkspace: (path: string, name?: string) => Promise<void>;
  agents: LiveAgentDto[];
  selectedPaneId: string | null;
  onSelectPane: (paneId: string) => void;
}

const CAPABILITY_LABELS: ReadonlyArray<{
  key: keyof AgentCapabilities;
  label: string;
}> = [
  { key: "interactive_pty", label: "PTY" },
  { key: "structured_events", label: "Events" },
  { key: "state_reporting", label: "State" },
  { key: "session_resume", label: "Resume" },
  { key: "approval_detection", label: "Approvals" },
  { key: "headless_execution", label: "Headless" },
  { key: "subagents", label: "Subagents" },
];

export function Sidebar({
  workspaces,
  selectedWorkspaceId,
  onSelectWorkspace,
  onOpenWorkspace,
  agents,
  selectedPaneId,
  onSelectPane,
}: SidebarProps) {
  const [showOpenForm, setShowOpenForm] = useState(false);
  const [pathInput, setPathInput] = useState("");
  const [nameInput, setNameInput] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  async function handleOpenSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const trimmedPath = pathInput.trim();
    if (!trimmedPath) {
      setFormError("Workspace path is required.");
      return;
    }

    setFormError(null);
    setSubmitting(true);
    try {
      await onOpenWorkspace(trimmedPath, nameInput.trim() || undefined);
      setPathInput("");
      setNameInput("");
      setShowOpenForm(false);
    } catch (err) {
      setFormError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <aside className="sidebar" aria-label="Workspaces and agents">
      <section className="pane-section" aria-labelledby="workspaces-heading">
        <div className="pane-header">
          <h2 id="workspaces-heading" className="pane-title">
            Workspaces
          </h2>
          <button
            type="button"
            className="btn btn--sm"
            onClick={() => {
              setShowOpenForm((prev) => !prev);
              setFormError(null);
            }}
            aria-expanded={showOpenForm}
          >
            {showOpenForm ? "Close" : "Open workspace"}
          </button>
        </div>

        {showOpenForm && (
          <form
            className="inline-form"
            onSubmit={handleOpenSubmit}
            aria-label="Open workspace form"
          >
            <label className="field-label">
              Repository path
              <input
                type="text"
                className="input mono"
                value={pathInput}
                onChange={(e) => setPathInput(e.target.value)}
                placeholder="/path/to/repository"
                autoFocus
              />
            </label>
            <label className="field-label">
              Display name (optional)
              <input
                type="text"
                className="input"
                value={nameInput}
                onChange={(e) => setNameInput(e.target.value)}
                placeholder="HexAgents"
              />
            </label>
            {formError && (
              <p className="field-error" role="alert">
                {formError}
              </p>
            )}
            <button
              type="submit"
              className="btn btn--primary btn--sm"
              disabled={submitting}
            >
              {submitting ? "Opening..." : "Add workspace"}
            </button>
          </form>
        )}

        {workspaces.length === 0 ? (
          <p className="empty-state">No workspaces registered yet.</p>
        ) : (
          <ul className="list-reset">
            {workspaces.map((ws) => (
              <li key={ws.id}>
                <button
                  type="button"
                  className="workspace-row"
                  aria-current={
                    ws.id === selectedWorkspaceId ? "true" : undefined
                  }
                  onClick={() => onSelectWorkspace(ws.id)}
                >
                  <span className="workspace-name">{ws.name}</span>
                  <span className="workspace-path" title={ws.root_path}>
                    {ws.root_path}
                  </span>
                  {ws.branch && (
                    <span className="workspace-branch">{ws.branch}</span>
                  )}
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="pane-section" aria-labelledby="agents-heading">
        <div className="pane-header">
          <h2 id="agents-heading" className="pane-title">
            Agents
          </h2>
          <span className="pane-count">{agents.length}</span>
        </div>

        {agents.length === 0 ? (
          <p className="empty-state">No agent adapters reported.</p>
        ) : (
          <ul className="list-reset">
            {agents.map((agent) => {
              const isSelectedPane =
                Boolean(agent.pane_id) && agent.pane_id === selectedPaneId;

              return (
                <li
                  key={`${agent.agent_key}-${agent.pane_id ?? "idle"}`}
                  className={`agent-row ${isSelectedPane ? "agent-row--selected" : ""}`}
                >
                  <div className="agent-row-top">
                    <div className="agent-identity">
                      <span className="agent-name">{agent.display_name}</span>
                      <span className="agent-meta">
                        {agent.agent_key}
                        {agent.pane_id ? ` · ${agent.pane_id}` : " · standby"}
                      </span>
                    </div>
                    <StateBadge state={agent.state} />
                  </div>

                  <div
                    className="capability-list"
                    aria-label={`${agent.display_name} capabilities`}
                  >
                    {CAPABILITY_LABELS.map(({ key, label }) => {
                      const supported = agent.capabilities[key];
                      return (
                        <span
                          key={key}
                          className={`capability-pill ${
                            supported ? "" : "capability-pill--unsupported"
                          }`}
                          title={`${label}: ${supported ? "supported" : "unsupported"}`}
                        >
                          {label}
                        </span>
                      );
                    })}
                  </div>

                  {agent.pane_id && (
                    <div>
                      <button
                        type="button"
                        className="btn btn--sm"
                        onClick={() => onSelectPane(agent.pane_id!)}
                      >
                        {isSelectedPane ? "Viewing terminal" : "Open terminal"}
                      </button>
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>
    </aside>
  );
}
