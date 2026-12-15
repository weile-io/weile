import type { CloseAnswer } from '../api/types';
import { t } from '../i18n';
import { isMac, keyLabel } from '../lib/keys';

interface Props {
  onAnswer: (choice: CloseAnswer) => void;
}

/** Einmalige Frage beim ersten Schließen des Fensters: im Hintergrund weiterlaufen oder beenden. */
export function CloseQuestion({ onAnswer }: Props) {
  const back = isMac() ? t('über das Dock oder das Symbol in der Menüleiste') : t('über das Tray-Symbol');
  return (
    <div className="wl-palette__backdrop">
      <div
        className="wl-palette wl-help wl-close-question"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="wl-close-question-title"
        aria-describedby="wl-close-question-text"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onAnswer('cancel');
          }
        }}
      >
        <h2 id="wl-close-question-title" className="wl-help__title">
          {t('Im Hintergrund weiterlaufen?')}
        </h2>
        <div id="wl-close-question-text">
          <p className="wl-hint">
            {t('Dann bleibt die Schnellnotiz verfügbar, auch wenn das Fenster geschlossen ist. Zurück kommt das Fenster {back} oder durch erneutes Starten der App.', { back })}
          </p>
          <p className="wl-hint">
            {t('Beenden geht jederzeit mit')} <kbd>{keyLabel('Mod+Q')}</kbd>. {t('Die Einstellung lässt sich unter „Einstellungen“ ändern')} (
            <kbd>{keyLabel('Mod+,')}</kbd>).
          </p>
        </div>
        <div className="wl-close-question__actions">
          <button type="button" className="wl-btn wl-btn--quiet" onClick={() => onAnswer('cancel')}>
            {t('Abbrechen')}
          </button>
          <button type="button" className="wl-btn" onClick={() => onAnswer('quit')}>
            {t('Beenden')}
          </button>
          <button type="button" className="wl-btn wl-btn--primary" autoFocus onClick={() => onAnswer('background')}>
            {t('Im Hintergrund weiterlaufen')}
          </button>
        </div>
      </div>
    </div>
  );
}
