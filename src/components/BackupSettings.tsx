import { useEffect, useState } from 'react';
import type { BackupInfo, BackupReason, BackupStatus, WeileApi } from '../api/types';
import { formatDay, formatTime } from '../lib/time';

const REASON: Record<BackupReason, string> = {
  daily: 'täglich',
  beforeMigration: 'vor Aktualisierung',
  beforeRestore: 'vor Wiederherstellung',
  manual: 'von Hand',
  beforeMove: 'vor Umzug/Wechsel',
};

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toLocaleString('de-DE', { maximumFractionDigits: 1 })} MB`;
}

const when = (b: BackupInfo) => `${formatDay(b.createdAt)}, ${formatTime(b.createdAt)}`;

interface Props {
  api: WeileApi;
  /** Als eigene Ansicht (Überschrift h1, Hinweis in der Browser-Vorschau) statt als Abschnitt. */
  page?: boolean;
  /** Nach dem Wiederherstellen: Oberfläche neu laden (Standard: Seite neu laden). */
  onRestored?: () => void;
}

/** Backups der Datenbank (F21, nur Desktop): Stand, Ort, „Jetzt sichern“, Wiederherstellen. */
export function BackupSettings({ api, page = false, onRestored = () => window.location.reload() }: Props) {
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    const load = () =>
      api.backupStatus().then(
        (s) => {
          setStatus(s);
          setLoaded(true);
        },
        (e) => setFailure(String(e)),
      );
    load();
    return api.onBackupWarning(load);
  }, [api]);

  if (!status && !failure) {
    return page && loaded ? (
      <main className="wl-trash wl-backups">
        <h1 className="wl-trash__title">Backups</h1>
        <p className="wl-hint">Backups gibt es nur in der Desktop-App.</p>
      </main>
    ) : null;
  }

  const run = async (f: () => Promise<BackupStatus | null>) => {
    setFailure(null);
    setBusy(true);
    try {
      const s = await f();
      if (s) setStatus(s);
    } catch (e) {
      setFailure(String(e));
    } finally {
      setBusy(false);
    }
  };

  const restore = async (fileName: string) => {
    setFailure(null);
    setBusy(true);
    try {
      await api.restoreBackup(fileName);
      onRestored();
    } catch (e) {
      setFailure(String(e));
      setBusy(false);
    }
  };

  const latest = status?.backups[0];

  return (
    <Wrapper page={page}>
      {status && (
        <>
          <p className="wl-help__backupline">
            {latest ? (
              <>
                Letztes Backup: <strong>{when(latest)}</strong> ({REASON[latest.reason]}, geprüft)
              </>
            ) : (
              'Noch kein Backup.'
            )}{' '}
            <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.backupNow())}>
              Jetzt sichern
            </button>
          </p>
          <div className="wl-help__quickstate">
            <span className="wl-hint">Ort:</span>
            <code className="wl-help__token">{status.dir}</code>
            <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.chooseBackupDir())}>
              Ordner wählen …
            </button>
            {!status.isDefault && (
              <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.resetBackupDir())}>
                Standard
              </button>
            )}
          </div>
          <p className="wl-hint">
            Automatisch einmal am Tag und vor jeder Aktualisierung der Datenbank. Aufbewahrt werden die letzten 7 Tage, 4 Wochen und
            12 Monate. Ein Backup auf derselben Festplatte schützt nicht vor deren Ausfall. Endgültig Gelöschtes steckt noch in
            älteren Backups, bis diese wegfallen.
          </p>
          {status.warnings.map((w, i) => (
            <p key={i} className="wl-hint wl-hint--error" role="alert">
              {w}
            </p>
          ))}
          {status.warnings.length > 0 && (
            <button
              type="button"
              className="wl-btn wl-btn--small"
              onClick={() => void api.clearBackupWarnings().then(() => setStatus({ ...status, warnings: [] }))}
            >
              Meldungen ausblenden
            </button>
          )}
          {status.backups.length > 0 && (
            <details className="wl-help__backups" open={page}>
              <summary>Alle Backups ({status.backups.length})</summary>
              <ul className="wl-help__backuplist">
                {status.backups.map((b) => (
                  <li key={b.fileName}>
                    <span>
                      {when(b)} · {REASON[b.reason]} · {formatSize(b.size)}
                    </span>
                    {confirm === b.fileName ? (
                      <span className="wl-confirm" role="group" aria-label="Wiederherstellen bestätigen">
                        <span className="wl-hint">Aktuellen Stand vorher sichern und diesen zurückholen?</span>
                        <button type="button" className="wl-btn wl-btn--small wl-btn--danger" disabled={busy} onClick={() => void restore(b.fileName)}>
                          Ja, wiederherstellen
                        </button>
                        <button type="button" className="wl-btn wl-btn--small" onClick={() => setConfirm(null)}>
                          Abbrechen
                        </button>
                      </span>
                    ) : (
                      <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => setConfirm(b.fileName)}>
                        Wiederherstellen …
                      </button>
                    )}
                  </li>
                ))}
              </ul>
            </details>
          )}
        </>
      )}
      {failure && (
        <p className="wl-hint wl-hint--error" role="alert">
          {failure}
        </p>
      )}
    </Wrapper>
  );
}

function Wrapper({ page, children }: { page: boolean; children: React.ReactNode }) {
  return page ? (
    <main className="wl-trash wl-backups" aria-label="Backups">
      <h1 className="wl-trash__title">Backups</h1>
      {children}
    </main>
  ) : (
    <section className="wl-help__quick" aria-label="Backups">
      <h3 className="wl-help__subtitle">Backups</h3>
      {children}
    </section>
  );
}
