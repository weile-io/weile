import { useSyncExternalStore } from 'react';
import { subscribeSaveState, unsavedTexts } from '../lib/pendingSaves';
import { t } from '../i18n';
import { CopyUnsaved } from './CopyUnsaved';

/**
 * Dieses Fenster zeigt noch die bisherige Bibliothek und kann nichts mehr speichern. Bewusst kein Dialog
 * über allem: Der geschriebene Text bleibt zu sehen und zu markieren.
 */
export function LibraryReplaced({ reload }: { reload: () => void }) {
  const unsaved = useSyncExternalStore(subscribeSaveState, () => unsavedTexts().length > 0);
  return (
    <div className="wl-replaced" role="alert">
      <strong>{t('Die Bibliothek wurde ersetzt')}</strong>
      <p>
        {unsaved
          ? t('Dieses Fenster zeigt noch die bisherige. Was du hier zuletzt geschrieben hast, ist nicht gespeichert: Kopiere den Text, lade neu und füge ihn dann wieder ein.')
          : t('Dieses Fenster zeigt noch die bisherige und kann nichts mehr speichern. Lade neu, um weiterzuarbeiten.')}
      </p>
      <div className="wl-sync__actions">
        {unsaved && <CopyUnsaved />}
        <button type="button" className={unsaved ? 'wl-btn' : 'wl-btn wl-btn--primary'} onClick={reload}>
          {t('Neu laden')}
        </button>
      </div>
    </div>
  );
}
