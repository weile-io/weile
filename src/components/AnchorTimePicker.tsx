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
    <div className="ctx-popover" role="dialog" aria-label="Ankerzeit ändern">
      <label htmlFor={inputId} className="ctx-label">
        Ankerzeit – als Text eingeben
      </label>
      <input
        id={inputId}
        className="ctx-input"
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
      <div className={text && parsed === null ? 'ctx-hint ctx-hint--error' : 'ctx-hint'} aria-live="polite">
        {!text ? `Aktuell: ${formatLong(value)}` : parsed !== null ? `→ ${formatLong(parsed)}` : 'Nicht erkannt'}
      </div>
      <div className="ctx-chips">
        {QUICK.map(([label, t]) => (
          <button key={t} type="button" className="ctx-chip" onClick={() => setText(t)}>
            {label}
          </button>
        ))}
      </div>
      <div className="ctx-actions">
        <button type="button" className="ctx-btn" onClick={onCancel}>
          Abbrechen
        </button>
        <button type="button" className="ctx-btn ctx-btn--primary" disabled={parsed === null} onClick={apply}>
          Übernehmen
        </button>
      </div>
    </div>
  );
}
