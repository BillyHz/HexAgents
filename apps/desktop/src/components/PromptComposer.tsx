import { useEffect, useState, type FormEvent, type KeyboardEvent } from "react";
import type { LiveAgentDto, Workspace } from "../types/protocol";

export interface PromptComposerProps {
  workspaces: Workspace[];
  agents: LiveAgentDto[];
  selectedWorkspaceId: string | null;
  disabled: boolean;
  onSubmitPrompt: (params: {
    workspacePath: string;
    agentKey: string;
    prompt: string;
    paneId?: string | null;
  }) => Promise<void>;
}

export function PromptComposer({
  workspaces,
  agents,
  selectedWorkspaceId,
  disabled,
  onSubmitPrompt,
}: PromptComposerProps) {
  const [workspacePath, setWorkspacePath] = useState("");
  const [agentKey, setAgentKey] = useState("");
  const [paneId, setPaneId] = useState("");
  const [prompt, setPrompt] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [submitting, setSubmitting] = useState(false);

  const uniqueAgents = Array.from(
    new Map(agents.map((a) => [a.agent_key, a])).values(),
  );

  useEffect(() => {
    const selectedWs = workspaces.find((w) => w.id === selectedWorkspaceId);
    if (selectedWs) {
      setWorkspacePath(selectedWs.root_path);
    } else if (!workspacePath && workspaces.length > 0) {
      setWorkspacePath(workspaces[0].root_path);
    }
  }, [workspaces, selectedWorkspaceId, workspacePath]);

  useEffect(() => {
    if (!agentKey && uniqueAgents.length > 0) {
      setAgentKey(uniqueAgents[0].agent_key);
    }
  }, [agentKey, uniqueAgents]);

  async function dispatchPrompt() {
    const trimmedWorkspace = workspacePath.trim();
    const trimmedAgent = agentKey.trim();
    const trimmedPrompt = prompt.trim();

    if (!trimmedWorkspace) {
      setError("Select or open a workspace before submitting a prompt.");
      return;
    }
    if (!trimmedAgent) {
      setError("Select an agent adapter before submitting a prompt.");
      return;
    }
    if (!trimmedPrompt) {
      setError("Prompt cannot be empty.");
      return;
    }

    setError(null);
    setSubmitting(true);
    try {
      await onSubmitPrompt({
        workspacePath: trimmedWorkspace,
        agentKey: trimmedAgent,
        prompt: trimmedPrompt,
        paneId: paneId.trim() || null,
      });
      setPrompt("");
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setSubmitting(false);
    }
  }

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    await dispatchPrompt();
  }

  function handleKeyDown(event: KeyboardEvent<HTMLTextAreaElement>) {
    if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
      event.preventDefault();
      if (!disabled && !submitting) {
        void dispatchPrompt();
      }
    }
  }

  return (
    <form
      className="composer"
      onSubmit={handleSubmit}
      aria-label="Safe prompt submission"
      noValidate
    >
      <div className="composer-controls">
        <label className="field-label">
          Workspace
          <select
            className="select"
            value={workspacePath}
            onChange={(e) => setWorkspacePath(e.target.value)}
            disabled={disabled || workspaces.length === 0}
            aria-label="Target workspace"
          >
            {workspaces.length === 0 ? (
              <option value="">No workspace available</option>
            ) : (
              workspaces.map((ws) => (
                <option key={ws.id} value={ws.root_path}>
                  {ws.name} ({ws.root_path})
                </option>
              ))
            )}
          </select>
        </label>

        <label className="field-label">
          Agent adapter
          <select
            className="select"
            value={agentKey}
            onChange={(e) => setAgentKey(e.target.value)}
            disabled={disabled || uniqueAgents.length === 0}
            aria-label="Target agent"
          >
            {uniqueAgents.length === 0 ? (
              <option value="">No agent available</option>
            ) : (
              uniqueAgents.map((agent) => (
                <option key={agent.agent_key} value={agent.agent_key}>
                  {agent.display_name} ({agent.agent_key})
                </option>
              ))
            )}
          </select>
        </label>

        <label className="field-label">
          Pane override (optional)
          <input
            type="text"
            className="input mono"
            value={paneId}
            onChange={(e) => setPaneId(e.target.value)}
            placeholder="auto-select live pane"
            disabled={disabled}
            aria-label="Target pane ID"
          />
        </label>
      </div>

      <label className="field-label">
        Prompt
        <textarea
          className="textarea"
          value={prompt}
          onChange={(e) => setPrompt(e.target.value)}
          onKeyDown={handleKeyDown}
          placeholder="Describe a bounded task for the selected agent. Secrets are redacted before persistence."
          disabled={disabled}
          aria-label="Prompt text"
        />
      </label>

      {error && (
        <p className="field-error" role="alert">
          {error}
        </p>
      )}

      <div className="composer-footer">
        <span className="composer-hint">
          Press Ctrl+Enter to dispatch. Observed states never auto-approve
          privileged actions.
        </span>
        <button
          type="submit"
          className="btn btn--primary"
          disabled={disabled || submitting}
        >
          {submitting ? "Submitting..." : "Submit prompt"}
        </button>
      </div>
    </form>
  );
}
