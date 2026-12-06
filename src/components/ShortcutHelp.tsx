import { keyLabel, SHORTCUTS } from '../lib/keys';

/** Übersicht der Tastenkürzel (Strg/⌘ + /). */
export function ShortcutHelp({ onClose }: { onClose: () => void }) {
  return (
    <div className="ctx-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className="ctx-palette ctx-help"
        role="dialog"
        aria-modal="true"
        aria-label="Tastenkürzel"
        onKeyDown={(e) => {
          if (e.key === 'Escape') {
            e.stopPropagation();
            onClose();
          }
        }}
      >
        <div className="ctx-help__head">
          <h2 className="ctx-help__title">Tastenkürzel</h2>
          <button type="button" className="ctx-btn ctx-btn--quiet" autoFocus onClick={onClose}>
            Schließen
          </button>
        </div>
        <dl className="ctx-help__list">
          {SHORTCUTS.map((s) => (
            <div key={s.combo + s.label} className="ctx-help__row">
              <dt>
                <kbd>{keyLabel(s.combo)}</kbd>
              </dt>
              <dd>{s.label}</dd>
            </div>
          ))}
        </dl>
      </div>
    </div>
  );
}
