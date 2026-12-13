import { useEffect, useState } from 'react';
import type { ContextApi, LibraryOpenResult, LibraryStatus } from '../api/types';
import { isMac } from '../lib/keys';

const revealLabel = () =>
  isMac() ? 'Im Finder zeigen' : /Win/i.test(navigator.platform || navigator.userAgent) ? 'Im Explorer zeigen' : 'Im Dateimanager zeigen';

interface Props {
  api: ContextApi;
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
      <main className="ctx-trash ctx-library" aria-label="Speicherort">
        <h1 className="ctx-trash__title">Speicherort</h1>
        {loaded && <p className="ctx-hint">Den Speicherort gibt es nur in der Desktop-App.</p>}
        {failure && (
          <p className="ctx-hint ctx-hint--error" role="alert">
            {failure}
          </p>
        )}
      </main>
    );
  }

  return (
    <main className="ctx-trash ctx-library" aria-label="Speicherort">
      <h1 className="ctx-trash__title">Speicherort</h1>
      <p className="ctx-hint">
        Notizen, Anhänge und Backups liegen zusammen in einem Ordner, der Bibliothek{status.isDefault ? ' (Standardordner der App)' : ''}.
      </p>
      <div className="ctx-help__quickstate">
        <code className="ctx-help__token">{status.dir}</code>
        <button type="button" className="ctx-btn ctx-btn--small" onClick={() => api.revealLibrary().catch((e) => setFailure(String(e)))}>
          {revealLabel()}
        </button>
      </div>
      {status.syncService && (
        <p className="ctx-notice ctx-library__warn" role="note">
          <span>
            <strong>Achtung:</strong> Dieser Ordner liegt in {status.syncService}. Sync-Dienste übertragen die Datenbank und ihre
            Hilfsdateien einzeln und zeitversetzt; dabei kann die Datenbank beschädigt werden oder Änderungen gehen verloren. Besser
            einen Ordner außerhalb wählen und nur die Backups dorthin legen.
          </span>
        </p>
      )}

      <section className="ctx-library__actions" aria-label="Bibliothek ändern">
        <button type="button" className="ctx-btn" disabled={!!busy} onClick={() =>
            void run('move', async () => {
              if (await api.moveLibrary()) onSwitched();
            })
          }>
          {busy === 'move' ? 'Wird verschoben …' : 'Verschieben …'}
        </button>
        <button type="button" className="ctx-btn" disabled={!!busy} onClick={() => void run('open', async () => handleOpen(await api.openLibrary(false)))}>
          Andere Bibliothek öffnen …
        </button>
        {status.defaultHasLibrary && (
          <button type="button" className="ctx-btn" disabled={!!busy} onClick={() => void run('default', async () => handleOpen(await api.openLibrary(true)))}>
            Bibliothek im Standardordner öffnen
          </button>
        )}
      </section>
      <p className="ctx-hint">
        <strong>Verschieben</strong> kopiert alles in einen leeren Ordner, prüft die Kopie und arbeitet dann dort weiter; vorher wird ein
        Backup angelegt. Der alte Ordner bleibt, bis du ihn löschst. <strong>Andere Bibliothek öffnen</strong> wechselt zu einer vorhandenen
        Bibliothek (z. B. auf einer externen Platte); die jetzige bleibt unverändert.
      </p>

      {locked && (
        <div className="ctx-notice" role="alertdialog" aria-label="Bibliothek gesperrt">
          <span>
            Die Bibliothek unter <code>{locked.dir}</code> ist auf „{locked.host}“ geöffnet (seit {locked.since}). Gleichzeitig auf zwei
            Rechnern zu arbeiten kann Daten zerstören. Wurde context dort nicht sauber beendet, kannst du sie trotzdem öffnen.
          </span>
          <button
            type="button"
            className="ctx-btn ctx-btn--danger"
            disabled={!!busy}
            onClick={() => void run('confirm', async () => handleOpen(await api.confirmOpenLibrary()))}
          >
            Trotzdem öffnen
          </button>
          <button type="button" className="ctx-btn" onClick={() => setLocked(null)}>
            Abbrechen
          </button>
        </div>
      )}

      {status.previous && (
        <section className="ctx-library__previous" aria-label="Alter Ordner">
          <p>
            Vom Umzug liegt noch die alte Bibliothek unter <code>{status.previous}</code>.
          </p>
          {confirmDelete ? (
            <span className="ctx-confirm" role="group" aria-label="Löschen bestätigen">
              <span className="ctx-hint">Datenbank, Anhänge und Backups dort löschen? Andere Dateien bleiben.</span>
              <button
                type="button"
                className="ctx-btn ctx-btn--small ctx-btn--danger"
                disabled={!!busy}
                onClick={() =>
                  void run('delete', async () => {
                    setStatus(await api.deletePreviousLibrary());
                    setConfirmDelete(false);
                  })
                }
              >
                Ja, alten Ordner löschen
              </button>
              <button type="button" className="ctx-btn ctx-btn--small" onClick={() => setConfirmDelete(false)}>
                Abbrechen
              </button>
            </span>
          ) : (
            <button type="button" className="ctx-btn ctx-btn--small" onClick={() => setConfirmDelete(true)}>
              Alten Ordner löschen …
            </button>
          )}
        </section>
      )}

      {failure && (
        <p className="ctx-hint ctx-hint--error" role="alert">
          {failure}
        </p>
      )}
      <p className="ctx-hint">Geöffnet auf: {status.host}</p>
    </main>
  );
}
