import { useEffect } from 'react';
import { flushAll } from '../lib/pendingSaves';
import { useSaveState } from '../lib/useSaveState';
import { keyLabel } from '../lib/keys';
import { CheckIcon, SaveIcon } from './icons';

/**
 * Speicherstatus und „Speichern“. Weile speichert ohnehin automatisch; der Knopf zeigt das und
 * schreibt auf Wunsch sofort (auch mit Strg/⌘+S).
 */
export function SaveButton() {
  const state = useSaveState();

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 's') {
        e.preventDefault(); // nicht „Seite speichern“ der Webansicht
        void flushAll();
      }
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, []);

  const label = {
    saved: 'Gespeichert',
    pending: 'Speichern',
    saving: 'Speichert …',
    failed: 'Nicht gespeichert – erneut versuchen',
  }[state];
  return (
    <button
      type="button"
      className={`ctx-btn ctx-btn--quiet ctx-save ctx-save--${state}`}
      title={state === 'saved' ? 'Alles gespeichert (Weile speichert automatisch)' : `Jetzt speichern (${keyLabel('Mod+S')})`}
      aria-live="polite"
      disabled={state === 'saved' || state === 'saving'}
      onClick={() => void flushAll()}
    >
      {state === 'saved' ? <CheckIcon /> : <SaveIcon />}
      <span>{label}</span>
    </button>
  );
}
