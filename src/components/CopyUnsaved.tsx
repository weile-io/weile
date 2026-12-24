import { useRef, useState, useSyncExternalStore } from 'react';
import { clearLost, lostTexts, subscribeSaveState, unsavedTexts, type UnsavedText } from '../lib/pendingSaves';
import { t } from '../i18n';

/** Kopiert, was sich nicht speichern ließ, mit Titel. */
export function CopyUnsaved({ texts = unsavedTexts, onCopied }: { texts?: () => UnsavedText[]; onCopied?: () => void }) {
  const [state, setState] = useState<'copied' | 'failed' | null>(null);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(
        texts()
          .map(({ title, text }) => [title, text].filter(Boolean).join('\n\n'))
          .join('\n\n---\n\n'),
      );
      setState('copied');
      onCopied?.();
    } catch {
      setState('failed');
    }
  };
  return (
    <>
      <button type="button" className="wl-btn wl-btn--primary" onClick={() => void copy()}>
        {t('Text kopieren')}
      </button>
      <span className="wl-hint" role="status">
        {state === 'copied' && t('Kopiert.')}
        {state === 'failed' && t('Kopieren ging nicht. Bitte den Text markieren und von Hand kopieren.')}
      </span>
    </>
  );
}

/** Ging beim Verlassen dieser Notiz oder Person etwas nicht zu speichern, das noch niemand kopiert hat? */
export const useLost = (id: string) => useSyncExternalStore(subscribeSaveState, () => lostTexts(id).length > 0);

/** Bietet an, was beim Verlassen nicht mehr zu speichern war. `deleting`: Es hält das Löschen auf. */
export function LostText({ id, deleting }: { id: string; deleting?: boolean }) {
  const lost = useLost(id);
  // Bleibt nach dem Kopieren stehen: Ein zweiter Klick leert sonst die Zwischenablage.
  const texts = useRef<UnsavedText[]>([]);
  if (lost) texts.current = lostTexts(id);
  if (!texts.current.length) return null;
  return (
    <div className="wl-notice wl-notice--lost" role={deleting ? 'alert' : 'status'}>
      {lost && (
        <span>
          {t('Deine letzte Eingabe ließ sich nicht speichern und steht nur noch hier. Kopiere den Text, damit er nicht verloren geht.')}
          {deleting && ` ${t('Danach kannst du löschen.')}`}
        </span>
      )}
      <CopyUnsaved texts={() => texts.current} onCopied={() => clearLost(id)} />
    </div>
  );
}
