import type { EventRecord } from "../types/protocol";

export interface ActivityFeedProps {
  events: EventRecord[];
}

function formatTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return date.toISOString().slice(11, 19);
}

export function ActivityFeed({ events }: ActivityFeedProps) {
  return (
    <aside className="activity-rail" aria-labelledby="activity-heading">
      <div className="pane-header">
        <h2 id="activity-heading" className="pane-title">
          Activity Stream
        </h2>
        <span className="pane-count">{events.length}</span>
      </div>

      {events.length === 0 ? (
        <p className="empty-state">No immutable events recorded yet.</p>
      ) : (
        <ol className="list-reset">
          {events.map((evt) => (
            <li key={evt.id} className="event-row">
              <div className="event-row-top">
                <span className="event-kind">
                  #{evt.seq} {evt.kind}
                </span>
                <time className="event-time" dateTime={evt.timestamp}>
                  {formatTime(evt.timestamp)}
                </time>
              </div>
              <p className="event-payload" title={evt.payload_json}>
                {evt.payload_json}
              </p>
            </li>
          ))}
        </ol>
      )}
    </aside>
  );
}
