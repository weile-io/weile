import { keyLabel, SHORTCUTS } from "../lib/keys";
import { t } from "../i18n";

interface Props {
  onClose: () => void;
}

/** Übersicht der Tastenkürzel (Strg/⌘ + /). */
export function ShortcutHelp({ onClose }: Props) {
  return (
    <div
      className="wl-palette__backdrop"
      onMouseDown={(e) => e.target === e.currentTarget && onClose()}
    >
      <div
        className="wl-palette wl-help"
        role="dialog"
        aria-modal="true"
        aria-label={t('Tastenkürzel')}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            onClose();
          }
        }}
      >
        <div className="wl-help__head">
          <h2 className="wl-help__title">{t('Tastenkürzel')}</h2>
          <button
            type="button"
            className="wl-btn wl-btn--quiet"
            autoFocus
            onClick={onClose}
          >
            {t('Schließen')}
          </button>
        </div>
        <dl className="wl-help__list">
          {SHORTCUTS.map((s) => (
            <div key={s.combo + s.label} className="wl-help__row">
              <dt>
                <kbd>{keyLabel(s.combo)}</kbd>
              </dt>
              <dd>{t(s.label)}</dd>
            </div>
          ))}
        </dl>
        <p className="wl-hint">
          {t('Schnellnotiz-Kürzel, Hintergrund, Autostart, Erinnerungen und den Zugang für KI-Agenten stehen unter „Einstellungen“')} (
          <kbd>{keyLabel("Mod+,")}</kbd>).
        </p>
      </div>
    </div>
  );
}
