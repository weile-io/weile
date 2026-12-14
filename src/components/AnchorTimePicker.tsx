import { useId, useState } from 'react';
import { formatLong, parseGermanTime } from '../lib/time';

interface Props {
  value: number;
  now: () => number;
  onApply: (ms: number) => void;
  onCancel: () => void;
}

const QUICK: [string, string][] = [
  ['Jetzt', 'jetzt'],
  ['Vor 1 Stunde', 'vor 1 stunde'],
  ['Heute 9:00', 'heute 9:00'],
  ['Gestern 15:00', 'gestern 15:00'],
];

/** Ankerzeit ändern: Texteingabe mit Live-Vorschau plus Schnellauswahl. */
export function AnchorTimePicker({ value, now, onApply, onCancel }: Props) {
  const inputId = useId();
  const [text, setText] = useState('');
  const parsed = text ? parseGermanTime(text, now()) : null;

  const apply = () => {
    if (parsed !== null) onApply(parsed);
  };

  return (
    <div className="wl-popover" role="dialog" aria-label="Ankerzeit ändern">
      <label htmlFor={inputId} className="wl-label">
        Ankerzeit – als Text eingeben
      </label>
      <input
        id={inputId}
        className="wl-input"
        autoFocus
        value={text}
        placeholder="z. B. gestern 15 Uhr · Mo 9:00 · vor 2 Stunden · 3.12. 14:00"
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === 'Enter') apply();
          if (e.key === 'Escape') {
            e.stopPropagation();
            onCancel();
          }
        }}
      />
      <div className={text && parsed === null ? 'wl-hint wl-hint--error' : 'wl-hint'} aria-live="polite">
        {!text ? `Aktuell: ${formatLong(value)}` : parsed !== null ? `→ ${formatLong(parsed)}` : 'Nicht erkannt'}
      </div>
      <div className="wl-chips">
        {QUICK.map(([label, t]) => (
          <button key={t} type="button" className="wl-chip" onClick={() => setText(t)}>
            {label}
          </button>
        ))}
      </div>
      <div className="wl-actions">
        <button type="button" className="wl-btn" onClick={onCancel}>
          Abbrechen
        </button>
        <button type="button" className="wl-btn wl-btn--primary" disabled={parsed === null} onClick={apply}>
          Übernehmen
        </button>
      </div>
    </div>
  );
}
