import type { CloseAnswer } from '../api/types';
import { isMac, keyLabel } from '../lib/keys';

interface Props {
  onAnswer: (choice: CloseAnswer) => void;
}

/** Einmalige Frage beim ersten Schließen des Fensters: im Hintergrund weiterlaufen oder beenden. */
export function CloseQuestion({ onAnswer }: Props) {
  const back = isMac() ? 'über das Dock oder das Symbol in der Menüleiste' : 'über das Tray-Symbol';
  return (
    <div className="ctx-palette__backdrop">
      <div
        className="ctx-palette ctx-help ctx-close-question"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="ctx-close-question-title"
        aria-describedby="ctx-close-question-text"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onAnswer('cancel');
          }
        }}
      >
        <h2 id="ctx-close-question-title" className="ctx-help__title">
          Im Hintergrund weiterlaufen?
        </h2>
        <div id="ctx-close-question-text">
          <p className="ctx-hint">
            Dann bleibt die Schnellnotiz verfügbar, auch wenn das Fenster geschlossen ist. Zurück kommt das Fenster {back} oder
            durch erneutes Starten der App.
          </p>
          <p className="ctx-hint">
            Beenden geht jederzeit mit <kbd>{keyLabel('Mod+Q')}</kbd>. Die Einstellung lässt sich unter „Einstellungen“{' '}
            (<kbd>{keyLabel('Mod+,')}</kbd>) ändern.
          </p>
        </div>
        <div className="ctx-close-question__actions">
          <button type="button" className="ctx-btn ctx-btn--quiet" onClick={() => onAnswer('cancel')}>
            Abbrechen
          </button>
          <button type="button" className="ctx-btn" onClick={() => onAnswer('quit')}>
            Beenden
          </button>
          <button type="button" className="ctx-btn ctx-btn--primary" autoFocus onClick={() => onAnswer('background')}>
            Im Hintergrund weiterlaufen
          </button>
        </div>
      </div>
    </div>
  );
}
