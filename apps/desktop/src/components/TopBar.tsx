import type { DaemonHandshake } from "../types/protocol";

export interface TopBarProps {
  connected: boolean;
  reconnecting: boolean;
  mode: "tauri" | "preview";
  handshake: DaemonHandshake | null;
  theme: "dark" | "light";
  onReconnect: () => void;
  onToggleTheme: () => void;
}

export function TopBar({
  connected,
  reconnecting,
  mode,
  handshake,
  theme,
  onReconnect,
  onToggleTheme,
}: TopBarProps) {
  return (
    <header className="topbar">
      <div className="topbar-brand">
        <span className="brand-mark" aria-hidden="true">
          HX
        </span>
        <h1 className="brand-title">HexAgents</h1>
        <div className="topbar-meta" aria-label="Daemon runtime status">
          <span className="status-pill">
            <span
              className={`status-dot ${
                connected
                  ? "status-dot--ok"
                  : reconnecting
                    ? "status-dot--warn"
                    : "status-dot--error"
              }`}
              aria-hidden="true"
            />
            {connected
              ? `Daemon v${handshake?.protocol_version ?? 1}`
              : reconnecting
                ? "Reconnecting..."
                : "Daemon offline"}
          </span>

          <span className="status-pill">
            <span
              className={`status-dot ${
                handshake?.db_ready ? "status-dot--ok" : "status-dot--error"
              }`}
              aria-hidden="true"
            />
            DB {handshake?.db_ready ? "ready" : "unavailable"}
          </span>

          <span className="status-pill">
            <span
              className={`status-dot ${
                handshake?.herdr_reachable
                  ? "status-dot--ok"
                  : "status-dot--warn"
              }`}
              aria-hidden="true"
            />
            Herdr {handshake?.herdr_reachable ? "connected" : "unreachable"}
          </span>

          {mode === "preview" && (
            <span className="status-pill" title="Running outside Tauri shell">
              Preview mode
            </span>
          )}
        </div>
      </div>

      <div className="topbar-actions">
        <button
          type="button"
          className="btn btn--ghost"
          onClick={onToggleTheme}
          aria-label={`Switch to ${theme === "dark" ? "light" : "dark"} theme`}
        >
          {theme === "dark" ? "Light theme" : "Dark theme"}
        </button>
        <button
          type="button"
          className="btn"
          onClick={onReconnect}
          disabled={reconnecting}
        >
          {reconnecting ? "Reconnecting..." : "Reconnect daemon"}
        </button>
      </div>
    </header>
  );
}
