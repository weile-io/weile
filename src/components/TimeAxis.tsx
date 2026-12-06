import type { DocumentMeta } from '../api/types';
import { DAY, formatDay, formatTime } from '../lib/time';
import { axisPosition, axisRange, axisTime } from '../lib/timeline';

interface Props {
  docs: DocumentMeta[];
  now: number;
  /** Klick auf die Achse: neues Dokument zu diesem Zeitpunkt. */
  onPick: (ms: number) => void;
}

/** Schmale, maßstabsgetreue Zeitachse neben der Timeline-Liste. */
export function TimeAxis({ docs, now, onPick }: Props) {
  const range = axisRange(docs, now);
  const days: number[] = [];
  for (let t = range.top - DAY; t >= range.bottom; t -= DAY) days.push(t);
  const pct = (ms: number) => `${(axisPosition(ms, range) * 100).toFixed(3)}%`;

  return (
    <div className="ctx-axis">
      <div className="ctx-axis__end">{formatDay(range.top - 1)}</div>
      <button
        type="button"
        className="ctx-axis__track"
        aria-label="Zeitachse – Klick legt ein Dokument zu diesem Zeitpunkt an"
        title="Klicken: Dokument zu diesem Zeitpunkt anlegen"
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const at = axisTime((e.clientY - r.top) / (r.height || 1), range);
          onPick(Math.min(at, now));
        }}
      >
        <span className="ctx-axis__line" aria-hidden="true" />
        {days.map((d) => (
          <span key={d} className="ctx-axis__tick" style={{ top: pct(d) }} aria-hidden="true">
            {new Date(d).getDate()}.
          </span>
        ))}
        <span className="ctx-axis__now" style={{ top: pct(now) }} aria-hidden="true" />
        {docs.map((d) => (
          <span
            key={d.id}
            className="ctx-axis__dot"
            style={{ top: pct(d.anchorAt) }}
            title={`${formatDay(d.anchorAt)} ${formatTime(d.anchorAt)}`}
            aria-hidden="true"
          />
        ))}
      </button>
      <div className="ctx-axis__end">{formatDay(range.bottom)}</div>
    </div>
  );
}
