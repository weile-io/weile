import { useEffect, useState } from 'react';
import type { WeileApi, LibraryOpenResult, LibraryStatus } from '../api/types';
import { isMac } from '../lib/keys';
import { replacingLibrary } from '../lib/libraryReplaced';
import { useSync } from '../lib/sync';
import { t, tj } from '../i18n';

const revealLabel = () =>
  t(isMac() ? 'Im Finder zeigen' : /Win/i.test(navigator.platform || navigator.userAgent) ? 'Im Explorer zeigen' : 'Im Dateimanager zeigen');

interface Props {
  api: WeileApi;
  /** Nach Umzug oder Wechsel: Oberfläche neu laden (Standard: Seite neu laden). */
  onSwitched?: () => void;
}

/** Bibliotheksordner (F22): wo Notizen, Anhänge und Backups liegen; verschieben und wechseln. */
export function LibraryView({ api, onSwitched = () => window.location.reload() }: Props) {
  const [status, setStatus] = useState<LibraryStatus | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [locked, setLocked] = useState<Extract<LibraryOpenResult, { kind: 'locked' }> | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const { status: sync } = useSync(api);
  const opening = (open: () => Promise<LibraryOpenResult>) => replacingLibrary(api, open, (r) => r.kind === 'opened');

  useEffect(() => {
    api.libraryStatus().then(
      (s) => {
        setStatus(s);
        setLoaded(true);
      },
      (e) => setFailure(String(e)),
    );
  }, [api]);

  const run = async (what: string, f: () => Promise<void>) => {
    setFailure(null);
    setBusy(what);
    try {
      await f();
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(null);
    }
  };

  const handleOpen = (r: LibraryOpenResult) => {
    if (r.kind === 'opened') onSwitched();
    else if (r.kind === 'locked') setLocked(r);
  };

  if (!status) {
    return (
      <main className="wl-trash wl-library" aria-label={t('Speicherort')}>
        <h1 className="wl-trash__title">{t('Speicherort')}</h1>
        {loaded && <p className="wl-hint">{t('Den Speicherort gibt es nur in der Desktop-App.')}</p>}
        {failure && (
          <p className="wl-hint wl-hint--error" role="alert">
            {failure}
          </p>
        )}
      </main>
    );
  }

  return (
    <main className="wl-trash wl-library" aria-label={t('Speicherort')}>
      <h1 className="wl-trash__title">{t('Speicherort')}</h1>
      <p className="wl-hint">
        {status.isDefault
          ? t('Notizen, Anhänge und Backups liegen zusammen in einem Ordner, der Bibliothek (Standardordner der App).')
          : t('Notizen, Anhänge und Backups liegen zusammen in einem Ordner, der Bibliothek.')}
      </p>
      <div className="wl-help__quickstate">
        <code className="wl-help__token">{status.dir}</code>
        <button type="button" className="wl-btn wl-btn--small" onClick={() => api.revealLibrary().catch((e) => setFailure(String(e)))}>
          {revealLabel()}
        </button>
      </div>
      {status.syncService && (
        <p className="wl-notice wl-library__warn" role="note">
          <span>
            <strong>{t('Achtung:')}</strong>{' '}
            {t(
              'Dieser Ordner liegt in {service}. Sync-Dienste übertragen die Datenbank und ihre Hilfsdateien einzeln und zeitversetzt; dabei kann die Datenbank beschädigt werden oder Änderungen gehen verloren. Besser einen Ordner außerhalb wählen und nur die Backups dorthin legen.',
              { service: status.syncService },
            )}
          </span>
        </p>
      )}

      <section className="wl-library__actions" aria-label={t('Bibliothek ändern')}>
        <button type="button" className="wl-btn" disabled={!!busy} onClick={() =>
            void run('move', async () => {
              if (await replacingLibrary(api, () => api.moveLibrary(), (r) => r !== null)) onSwitched();
            })
          }>
          {busy === 'move' ? t('Wird verschoben …') : t('Verschieben …')}
        </button>
        <button type="button" className="wl-btn" disabled={!!busy} onClick={() => void run('open', async () => handleOpen(await opening(() => api.openLibrary(false))))}>
          {t('Andere Bibliothek öffnen …')}
        </button>
        <button type="button" className="wl-btn" disabled={!!busy} onClick={() => void run('restore', async () => handleOpen(await opening(() => api.createLibraryFromBackup())))}>
          {t('Bibliothek aus Sicherung anlegen …')}
        </button>
        {status.defaultHasLibrary && (
          <button type="button" className="wl-btn" disabled={!!busy} onClick={() => void run('default', async () => handleOpen(await opening(() => api.openLibrary(true))))}>
            {t('Bibliothek im Standardordner öffnen')}
          </button>
        )}
      </section>
      <p className="wl-hint">
        {tj(
          '{move} kopiert alles in einen leeren Ordner, prüft die Kopie und arbeitet dann dort weiter; vorher wird ein Backup angelegt. Der alte Ordner bleibt, bis du ihn löschst. {open} wechselt zu einer vorhandenen Bibliothek (z. B. auf einer externen Platte); die jetzige bleibt unverändert.',
          { move: <strong>{t('Verschieben')}</strong>, open: <strong>{t('Andere Bibliothek öffnen')}</strong> },
        )}
      </p>
      <p className="wl-hint">
        {tj(
          '{restore} holt eine Bibliothek aus einer Sicherungsdatei zurück, z. B. aus dem zweiten Sicherungsort nach einem Plattenausfall: Sicherung wählen, dann einen leeren Ordner. Anhänge werden aus dem Ordner attachments neben der Sicherung übernommen.',
          { restore: <strong>{t('Bibliothek aus Sicherung anlegen')}</strong> },
        )}
      </p>
      {!!sync?.available && sync.peers.length > 0 && (
        <p className="wl-hint" role="note">
          {t('Eine Bibliothek aus einer Sicherung gehört zunächst nicht zum Verbund, und Sync ist in ihr aus. „Wieder verbinden“ nimmt sie auf. Die jetzige bleibt verbunden, wenn du sie wieder öffnest.')}
        </p>
      )}

      {locked && (
        <div className="wl-notice" role="alertdialog" aria-label={t('Bibliothek gesperrt')}>
          <span>
            {tj(
              'Die Bibliothek unter {dir} ist auf „{host}“ geöffnet (seit {since}). Gleichzeitig auf zwei Rechnern zu arbeiten kann Daten zerstören. Wurde Weile dort nicht sauber beendet, kannst du sie trotzdem öffnen.',
              { dir: <code>{locked.dir}</code>, host: locked.host, since: locked.since },
            )}
          </span>
          <button
            type="button"
            className="wl-btn wl-btn--danger"
            disabled={!!busy}
            onClick={() => void run('confirm', async () => handleOpen(await opening(() => api.confirmOpenLibrary())))}
          >
            {t('Trotzdem öffnen')}
          </button>
          <button type="button" className="wl-btn" onClick={() => setLocked(null)}>
            {t('Abbrechen')}
          </button>
        </div>
      )}

      {status.previous && (
        <section className="wl-library__previous" aria-label={t('Alter Ordner')}>
          <p>
            {tj('Vom Umzug liegt noch die alte Bibliothek unter {dir}.', { dir: <code>{status.previous}</code> })}
          </p>
          {confirmDelete ? (
            <span className="wl-confirm" role="group" aria-label={t('Löschen bestätigen')}>
              <span className="wl-hint">{t('Datenbank, Anhänge und Backups dort löschen? Andere Dateien bleiben.')}</span>
              <button
                type="button"
                className="wl-btn wl-btn--small wl-btn--danger"
                disabled={!!busy}
                onClick={() =>
                  void run('delete', async () => {
                    setStatus(await api.deletePreviousLibrary());
                    setConfirmDelete(false);
                  })
                }
              >
                {t('Ja, alten Ordner löschen')}
              </button>
              <button type="button" className="wl-btn wl-btn--small" onClick={() => setConfirmDelete(false)}>
                {t('Abbrechen')}
              </button>
            </span>
          ) : (
            <button type="button" className="wl-btn wl-btn--small" onClick={() => setConfirmDelete(true)}>
              {t('Alten Ordner löschen …')}
            </button>
          )}
        </section>
      )}

      {failure && (
        <p className="wl-hint wl-hint--error" role="alert">
          {failure}
        </p>
      )}
      <p className="wl-hint">{t('Geöffnet auf: {host}', { host: status.host })}</p>
    </main>
  );
}
