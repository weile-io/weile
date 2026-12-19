import { useRef } from 'react';
import { t, tn } from '../i18n';
import type { DocumentMeta } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { type AxisRange, type AxisZoom, axisPosition, axisRange, axisScale, axisTime, axisUsesBars, axisWindow, weekCounts } from '../lib/timeline';

interface Props {
  docs: DocumentMeta[];
  now: number;
  /** Klick auf die Achse: neues Dokument zu diesem Zeitpunkt. */
  onPick: (ms: number) => void;
  /** Bei einer Suche: IDs der Treffer (werden hervorgehoben, der Rest abgeblendet). */
  highlight?: Set<string> | null;
  /** Zeitspanne der gerade sichtbaren Einträge; wird als Band auf der Achse gezeigt. */
  visible?: { newest: number; oldest: number } | null;
  /** Welcher Zeitraum auf die Achse passt; der Ausschnitt folgt dem Band. */
  zoom?: AxisZoom;
}

/**
 * Schmale, maßstabsgetreue Zeitachse neben der Timeline-Liste. Kurze Ausschnitte zeigen jede Notiz
 * als Punkt, lange (Jahr, alles) Balken je Woche, deren Länge die Zahl der Notizen zeigt.
 */
export function TimeAxis({ docs, now, onPick, highlight = null, visible = null, zoom = 'all' }: Props) {
  const full = axisRange(docs, now);
  // Der Ausschnitt bleibt stehen, solange das Band hineinpasst – sonst wandert die Achse bei
  // jedem Scrollschritt mit.
  const last = useRef<AxisRange | null>(null);
  const range = axisWindow(zoom, full, visible, last.current);
  last.current = range;
  const { labels, ticks } = axisScale(range);
  const bars = axisUsesBars(range);
  const pct = (ms: number) => `${(axisPosition(ms, range) * 100).toFixed(3)}%`;
  const inRange = (ms: number) => ms >= range.bottom && ms <= range.top;
  // Enden mit Jahreszahl, sobald sie nicht im laufenden Jahr liegen („Sa., 20. Dez. 2025“).
  const endLabel = (ms: number) => {
    const y = new Date(ms).getFullYear();
    return y === new Date(now).getFullYear() ? formatDay(ms) : `${formatDay(ms)} ${y}`;
  };

  let weeks: { start: number; end: number; count: number; hits: number }[] = [];
  if (bars) {
    const all = weekCounts(docs.map((d) => d.anchorAt), range);
    const hitTimes = highlight ? docs.filter((d) => highlight.has(d.id)).map((d) => d.anchorAt) : [];
    const hitWeeks = new Map(weekCounts(hitTimes, range).map((w) => [w.start, w.count]));
    weeks = all.map((w) => ({ ...w, hits: hitWeeks.get(w.start) ?? 0 }));
  }
  const most = Math.max(1, ...weeks.map((w) => w.count));

  return (
    <div className="wl-axis">
      <div className="wl-axis__end">{endLabel(range.top - 1)}</div>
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
          <span key={l.at} className={`wl-axis__tick${l.strong ? ' wl-axis__tick--strong' : ''}`} style={{ top: pct(l.at) }} aria-hidden="true">
            {l.text}
          </span>
        ))}
        {ticks.map((k) => (
          <span key={`b${k.at}`} className={`wl-axis__daystart${k.major ? ' wl-axis__daystart--major' : ''}`} style={{ top: pct(k.at) }} aria-hidden="true" />
        ))}
        {bars
          ? weeks.map((w) => (
              <span
                key={w.start}
                className={`wl-axis__bar${highlight ? (w.hits > 0 ? ' wl-axis__bar--hit' : ' wl-axis__bar--dim') : ''}`}
                style={{ top: pct(w.end), height: `calc(${pct(w.start)} - ${pct(w.end)} - 1px)`, width: `${4 + Math.round((24 * w.count) / most)}px` }}
                title={tn(w.count, '1 Notiz in der Woche ab {day}', '{n} Notizen in der Woche ab {day}', { day: formatDay(w.start) })}
                aria-hidden="true"
              />
            ))
          : docs
              .filter((d) => inRange(d.anchorAt))
              .map((d) => (
                <span
                  key={d.id}
                  className={`wl-axis__dot${highlight ? (highlight.has(d.id) ? ' wl-axis__dot--hit' : ' wl-axis__dot--dim') : ''}`}
                  style={{ top: pct(d.anchorAt) }}
                  title={`${formatDay(d.anchorAt)} ${formatTime(d.anchorAt)}`}
                  aria-hidden="true"
                />
              ))}
        {inRange(now) && <span className="wl-axis__now" style={{ top: pct(now) }} aria-hidden="true" />}
      </button>
      <div className="wl-axis__end">{endLabel(range.bottom)}</div>
      {bars && <div className="wl-axis__legend">{t('Balken = Notizen je Woche')}</div>}
    </div>
  );
}
