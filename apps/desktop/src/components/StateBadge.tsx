import type { AgentState, RunStatus } from "../types/protocol";

export interface StateBadgeProps {
  state: AgentState | RunStatus;
}

const KNOWN_STATES = new Set([
  "discovered",
  "starting",
  "working",
  "blocked",
  "idle",
  "completed",
  "failed",
  "cancelled",
  "pending",
  "running",
  "unknown",
]);

function normalizeStateClass(raw: string): string {
  const normalized = raw.trim().toLowerCase();
  if (KNOWN_STATES.has(normalized)) {
    return normalized;
  }
  return "unknown";
}

export function StateBadge({ state }: StateBadgeProps) {
  const normalized = normalizeStateClass(state);
  const displayLabel = state.trim() || "unknown";

  return (
    <span
      className={`state-badge state-badge--${normalized}`}
      aria-label={`Status: ${displayLabel}`}
      data-state={normalized}
    >
      <span className="state-badge-dot" aria-hidden="true" />
      <span>{displayLabel}</span>
    </span>
  );
}
