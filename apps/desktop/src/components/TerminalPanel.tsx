import type { TerminalOutputDto } from "../types/protocol";

export interface TerminalPanelProps {
  paneId: string | null;
  availablePaneIds: string[];
  output: TerminalOutputDto | null;
  loading: boolean;
  error: string | null;
  onSelectPane: (paneId: string) => void;
  onRefresh: () => void;
}

export function TerminalPanel({
  paneId,
  availablePaneIds,
  output,
  loading,
  error,
  onSelectPane,
  onRefresh,
}: TerminalPanelProps) {
  return (
    <section className="terminal-section" aria-labelledby="terminal-heading">
      <div className="terminal-toolbar">
        <div className="terminal-badges">
          <h2 id="terminal-heading" className="pane-title">
            Live Terminal Output
          </h2>

          {availablePaneIds.length > 0 && (
            <select
              className="select mono"
              style={{ width: "auto", padding: "2px 8px" }}
              value={paneId ?? ""}
              onChange={(e) => onSelectPane(e.target.value)}
              aria-label="Select terminal pane"
            >
              {availablePaneIds.map((id) => (
                <option key={id} value={id}>
                  {id}
                </option>
              ))}
            </select>
          )}

          {output?.redacted && (
            <span
              className="redacted-badge"
              aria-label="Sensitive values redacted"
            >
              Redacted
            </span>
          )}
        </div>

        <button
          type="button"
          className="btn btn--sm"
          onClick={onRefresh}
          disabled={!paneId || loading}
        >
          {loading ? "Refreshing..." : "Refresh output"}
        </button>
      </div>

      {!paneId ? (
        <div className="empty-state">
          Select an active agent pane to inspect redacted terminal output.
        </div>
      ) : error ? (
        <pre className="terminal-viewport" role="alert">
          {error}
        </pre>
      ) : (
        <pre
          className="terminal-viewport"
          aria-live="polite"
          aria-label={`Terminal output for ${paneId}`}
        >
          {output?.text || (loading ? "Reading pane output..." : "(no output)")}
        </pre>
      )}
    </section>
  );
}
