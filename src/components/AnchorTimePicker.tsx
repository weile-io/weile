import { useId, useState } from 'react';
import { t } from '../i18n';
import { formatLong, parseTime } from '../lib/time';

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
  const parsed = text ? parseTime(text, now()) : null;

  const apply = () => {
    if (parsed !== null) onApply(parsed);
  };

  return (
    <div className="wl-popover" role="dialog" aria-label={t('Ankerzeit ändern')}>
      <label htmlFor={inputId} className="wl-label">
        {t('Ankerzeit – als Text eingeben')}
      </label>
      <input
        id={inputId}
        className="wl-input"
        autoFocus
        value={text}
        placeholder={t('z. B. gestern 15 Uhr · Mo 9:00 · vor 2 Stunden · 3.12. 14:00')}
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
        {!text ? t('Aktuell: {value}', { value: formatLong(value) }) : parsed !== null ? `→ ${formatLong(parsed)}` : t('Nicht erkannt')}
      </div>
      <div className="wl-chips">
        {QUICK.map(([label, input]) => (
          <button key={input} type="button" className="wl-chip" onClick={() => setText(t(input))}>
            {t(label)}
          </button>
        ))}
      </div>
      <div className="wl-actions">
        <button type="button" className="wl-btn" onClick={onCancel}>
          {t('Abbrechen')}
        </button>
        <button type="button" className="wl-btn wl-btn--primary" disabled={parsed === null} onClick={apply}>
          {t('Übernehmen')}
        </button>
      </div>
    </div>
  );
}
