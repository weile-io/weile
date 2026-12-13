import { useId } from 'react';
import type { HistoryPoint } from '../api/types';
import { formatDay, formatTime } from '../lib/time';

interface Props {
  points: HistoryPoint[];
  /** Index in `points`; der letzte Punkt ist der aktuelle Stand. */
  index: number;
  onChange: (index: number) => void;
  onRestore: () => void;
  restoring: boolean;
  /** Für den angezeigten früheren Stand: wie viele Blöcke neu/geändert bzw. entfernt sind. */
  counts?: { changed: number; removed: number };
  /** Nur ansehen (Dokument im Papierkorb): kein Wiederherstellen eines Stands. */
  readOnly?: boolean;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Zeitschieberegler über dem Dokument. */
export function HistoryBar({ points, index, onChange, onRestore, restoring, counts, readOnly = false }: Props) {
  const inputId = useId();
  if (points.length < 2) {
    return (
      <div className="ctx-popover ctx-history">
        <p className="ctx-hint">Noch keine früheren Stände.</p>
      </div>
    );
  }
  const last = points.length - 1;
  const at = points[index].at;
  const isPast = index < last;
  return (
    <div className="ctx-popover ctx-history">
      <div className="ctx-history__row">
        <label htmlFor={inputId} className="ctx-label">
          Stand vom
        </label>
        <strong className="ctx-history__when">
          {formatDay(at)} · {formatTime(at)}
        </strong>
        {isPast ? (
          <span className="ctx-history__legends" role="status">
            <span className="ctx-history__legend">
              {counts ? plural(counts.changed, 'Block', 'Blöcke') + ' neu oder geändert' : 'geändert gegenüber dem Stand davor'}
            </span>
            {counts && counts.removed > 0 && (
              <span className="ctx-history__legend ctx-history__legend--removed">{plural(counts.removed, 'Block', 'Blöcke')} entfernt</span>
            )}
          </span>
        ) : (
          <span className="ctx-hint">{readOnly ? 'aktueller Stand' : 'aktueller Stand – bearbeitbar'}</span>
        )}
      </div>
      <input
        id={inputId}
        type="range"
        min={0}
        max={last}
        step={1}
        value={index}
        aria-valuetext={`${formatDay(at)} ${formatTime(at)}`}
        onChange={(e) => onChange(Number(e.target.value))}
      />
      <div className="ctx-history__ends">
        <span>
          {formatDay(points[0].at)} · {formatTime(points[0].at)}
        </span>
        <span>jetzt</span>
      </div>
      {isPast && (
        <div className="ctx-actions">
          <button type="button" className="ctx-btn" onClick={() => onChange(last)}>
            Zum aktuellen Stand
          </button>
          {readOnly ? (
            <span className="ctx-hint">Zum Wiederherstellen eines Stands erst das Dokument aus dem Papierkorb holen.</span>
          ) : (
            <button type="button" className="ctx-btn ctx-btn--primary" disabled={restoring} onClick={onRestore}>
              Diesen Stand wiederherstellen
            </button>
          )}
        </div>
      )}
    </div>
  );
}
