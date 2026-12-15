import { t } from '../i18n';
import type { DocumentMeta } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { axisLabels, axisPosition, axisRange, axisTime } from '../lib/timeline';

interface Props {
  docs: DocumentMeta[];
  now: number;
  /** Klick auf die Achse: neues Dokument zu diesem Zeitpunkt. */
  onPick: (ms: number) => void;
  /** Bei einer Suche: IDs der Treffer (werden hervorgehoben, der Rest abgeblendet). */
  highlight?: Set<string> | null;
  /** Zeitspanne der gerade sichtbaren Einträge; wird als Band auf der Achse gezeigt. */
  visible?: { newest: number; oldest: number } | null;
}

/** Schmale, maßstabsgetreue Zeitachse neben der Timeline-Liste. */
export function TimeAxis({ docs, now, onPick, highlight = null, visible = null }: Props) {
  const range = axisRange(docs, now);
  const labels = axisLabels(range);
  const pct = (ms: number) => `${(axisPosition(ms, range) * 100).toFixed(3)}%`;

  return (
    <div className="wl-axis">
      <div className="wl-axis__end">{formatDay(range.top - 1)}</div>
      <button
        type="button"
        className="wl-axis__track"
        aria-label={t('Zeitachse – Klick legt ein Dokument zu diesem Zeitpunkt an')}
        title={t('Klicken: Dokument zu diesem Zeitpunkt anlegen')}
        onClick={(e) => {
          const r = e.currentTarget.getBoundingClientRect();
          const at = axisTime((e.clientY - r.top) / (r.height || 1), range);
          onPick(Math.min(at, now));
        }}
      >
        {visible && (
          <span
            className="wl-axis__view"
            data-testid="axis-view"
            style={{ top: pct(visible.newest), height: `calc(${pct(visible.oldest)} - ${pct(visible.newest)})` }}
            aria-hidden="true"
          />
        )}
        <span className="wl-axis__line" aria-hidden="true" />
        {labels.map((l) => (
          <span key={l.day} className="wl-axis__tick" style={{ top: pct(l.at) }} aria-hidden="true">
            {l.text}
          </span>
        ))}
        {labels.map((l) => (
          <span key={`b${l.day}`} className="wl-axis__daystart" style={{ top: pct(l.day) }} aria-hidden="true" />
        ))}
        <span className="wl-axis__now" style={{ top: pct(now) }} aria-hidden="true" />
        {docs.map((d) => (
          <span
            key={d.id}
            className={`wl-axis__dot${highlight ? (highlight.has(d.id) ? ' wl-axis__dot--hit' : ' wl-axis__dot--dim') : ''}`}
            style={{ top: pct(d.anchorAt) }}
            title={`${formatDay(d.anchorAt)} ${formatTime(d.anchorAt)}`}
            aria-hidden="true"
          />
        ))}
      </button>
      <div className="wl-axis__end">{formatDay(range.bottom)}</div>
    </div>
  );
}
