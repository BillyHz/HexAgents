import type { BlockedAgentDto } from "../types/protocol";

export interface BlockedAlertBannerProps {
  blockedAgents: BlockedAgentDto[];
  onInspectPane: (paneId: string) => void;
}

export function BlockedAlertBanner({
  blockedAgents,
  onInspectPane,
}: BlockedAlertBannerProps) {
  if (blockedAgents.length === 0) {
    return null;
  }

  return (
    <section
      className="banner-blocked"
      role="alert"
      aria-live="assertive"
      aria-label="Blocked agent notifications"
    >
      <div className="banner-blocked-content">
        <div className="banner-blocked-title">
          <span>
            {blockedAgents.length === 1
              ? "1 agent blocked — human review required"
              : `${blockedAgents.length} agents blocked — human review required`}
          </span>
        </div>
        <p className="banner-blocked-policy">
          HexAgents never auto-approves blocked agents. Inspect the terminal
          pane and confirm any privileged action directly.
        </p>
        <ul className="banner-blocked-list">
          {blockedAgents.map((agent) => (
            <li
              key={`${agent.agent_key}-${agent.pane_id}`}
              className="banner-blocked-item"
            >
              <strong>{agent.display_name}</strong>
              <span className="mono">{agent.pane_id}</span>
              {agent.reason && <span>— {agent.reason}</span>}
              <button
                type="button"
                className="btn btn--sm"
                onClick={() => onInspectPane(agent.pane_id)}
              >
                Inspect pane
              </button>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
