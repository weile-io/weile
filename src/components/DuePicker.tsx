import { useEffect, useId, useRef, useState } from 'react';
import { t } from '../i18n';
import { registerDraft } from '../lib/pendingSaves';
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
  const draft = useRef('');
  draft.current = text;
  useEffect(() => registerDraft(() => (draft.current.trim() ? { title: t('Fälligkeit'), text: draft.current } : null)), []);
  const parsed = text ? parseDue(text, now()) : null;
  const apply = (due: Due | null) => due && onApply(due);
  const describe = (d: Due) => (d.allDay ? t('{day} (ganztägig)', { day: formatDue(d, now()) }) : formatLong(d.at));

  return (
    <div
      className="wl-popover wl-popover--due"
      role="dialog"
      aria-label={t('Fälligkeit')}
      // Klicks im Popover sollen den Editor nicht erreichen (sonst springt dort die Auswahl).
      onMouseDown={(e) => e.stopPropagation()}
    >
      <label htmlFor={inputId} className="wl-label">
        {t('Fällig – als Text eingeben')}
      </label>
      <input
        id={inputId}
        className="wl-input"
        autoFocus
        value={text}
        placeholder={t('z. B. morgen · Fr 14 Uhr · nächste Woche · 3.1.')}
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
        {!text
          ? value
            ? t('Aktuell: {value}', { value: describe(value) })
            : t('Ohne Uhrzeit gilt der ganze Tag.')
          : parsed
            ? `→ ${describe(parsed)}`
            : t('Nicht erkannt')}
      </div>
      <div className="wl-chips">
        {QUICK.map(([label, input]) => (
          <button key={input} type="button" className="wl-chip" onClick={() => apply(parseDue(input, now()))}>
            {t(label)}
          </button>
        ))}
      </div>
      <div className="wl-actions">
        {onRemove && (
          <button type="button" className="wl-btn wl-btn--quiet" onClick={onRemove}>
            {t('Entfernen')}
          </button>
        )}
        <span className="wl-spacer" />
        <button type="button" className="wl-btn" onClick={onCancel}>
          {t('Abbrechen')}
        </button>
        <button type="button" className="wl-btn wl-btn--primary" disabled={parsed === null} onClick={() => apply(parsed)}>
          {t('Übernehmen')}
        </button>
      </div>
    </div>
  );
}
