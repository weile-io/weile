import { useId, useState } from 'react';
import { formatDue, formatLong, parseDue, type Due } from '../lib/time';

interface Props {
  /** Aktuelle Fälligkeit, `null` wenn noch keine gesetzt ist. */
  value: Due | null;
  now: () => number;
  onApply: (due: Due) => void;
  /** Fälligkeit entfernen; fehlt, wenn es nichts zu entfernen gibt. */
  onRemove?: () => void;
  onCancel: () => void;
}

const QUICK: [string, string][] = [
  ['Heute', 'heute'],
  ['Morgen', 'morgen'],
  ['Freitag', 'fr'],
  ['Nächste Woche', 'nächste woche'],
];

/** Fälligkeit wählen: Texteingabe („morgen“, „Fr 14 Uhr“, „3.1.“) mit Vorschau plus Schnellauswahl. */
export function DuePicker({ value, now, onApply, onRemove, onCancel }: Props) {
  const inputId = useId();
  const [text, setText] = useState('');
  const parsed = text ? parseDue(text, now()) : null;
  const apply = (due: Due | null) => due && onApply(due);
  const describe = (d: Due) => (d.allDay ? `${formatDue(d, now())} (ganztägig)` : formatLong(d.at));

  return (
    <div
      className="wl-popover wl-popover--due"
      role="dialog"
      aria-label="Fälligkeit"
      // Klicks im Popover sollen den Editor nicht erreichen (sonst springt dort die Auswahl).
      onMouseDown={(e) => e.stopPropagation()}
    >
      <label htmlFor={inputId} className="wl-label">
        Fällig – als Text eingeben
      </label>
      <input
        id={inputId}
        className="wl-input"
        autoFocus
        value={text}
        placeholder="z. B. morgen · Fr 14 Uhr · nächste Woche · 3.1."
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === 'Enter') {
            e.preventDefault();
            apply(parsed);
          }
          if (e.key === 'Escape') {
            e.preventDefault();
            onCancel();
          }
        }}
      />
      <div className={text && parsed === null ? 'wl-hint wl-hint--error' : 'wl-hint'} aria-live="polite">
        {!text ? (value ? `Aktuell: ${describe(value)}` : 'Ohne Uhrzeit gilt der ganze Tag.') : parsed ? `→ ${describe(parsed)}` : 'Nicht erkannt'}
      </div>
      <div className="wl-chips">
        {QUICK.map(([label, t]) => (
          <button key={t} type="button" className="wl-chip" onClick={() => apply(parseDue(t, now()))}>
            {label}
          </button>
        ))}
      </div>
      <div className="wl-actions">
        {onRemove && (
          <button type="button" className="wl-btn wl-btn--quiet" onClick={onRemove}>
            Entfernen
          </button>
        )}
        <span className="wl-spacer" />
        <button type="button" className="wl-btn" onClick={onCancel}>
          Abbrechen
        </button>
        <button type="button" className="wl-btn wl-btn--primary" disabled={parsed === null} onClick={() => apply(parsed)}>
          Übernehmen
        </button>
      </div>
    </div>
  );
}
