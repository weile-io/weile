import { Component, type ReactNode } from 'react';
import { t } from '../i18n';

interface Props {
  children: ReactNode;
  /** Schließt die Notiz; daneben und in anderen Ansichten geht es weiter. */
  onClose: () => void;
  /** Zweite Spalte neben einer Notiz. */
  side?: boolean;
}

/**
 * Um jede offene Notiz: Scheitert ihre Anzeige, steht hier ein Hinweis mit einem Weg heraus. Ohne ihn bliebe das ganze Fenster
 * leer. Mit einem `key` je Notiz fängt die nächste neu an.
 */
export class NoteBoundary extends Component<Props, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  render() {
    const { children, onClose, side } = this.props;
    if (!this.state.failed) return children;
    const Pane = side ? 'section' : 'main';
    return (
      <div className={side ? 'wl-docwrap wl-docwrap--side' : 'wl-docwrap'}>
        <Pane className="wl-doc" aria-label={side ? t('Zweites Dokument') : undefined}>
          <div className="wl-notice" role="alert">
            <span>{t('Diese Notiz lässt sich gerade nicht anzeigen. Gelöscht ist nichts, und alles andere geht weiter.')}</span>
            <button type="button" className="wl-btn" onClick={() => this.setState({ failed: false })}>
              {t('Erneut versuchen')}
            </button>
            <button type="button" className="wl-btn" onClick={onClose}>
              {t('Notiz schließen')}
            </button>
          </div>
        </Pane>
      </div>
    );
  }
}
