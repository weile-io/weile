import { useState } from 'react';
import { unsavedTexts } from '../lib/pendingSaves';
import { t } from '../i18n';

/** Kopiert, was sich nicht speichern ließ, mit Titel. */
export function CopyUnsaved({ onCopied }: { onCopied?: () => void }) {
  const [state, setState] = useState<'copied' | 'failed' | null>(null);
  const copy = async () => {
    try {
      const texts = unsavedTexts().map(({ title, text }) => [title, text].filter(Boolean).join('\n\n'));
      await navigator.clipboard.writeText(texts.join('\n\n---\n\n'));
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
