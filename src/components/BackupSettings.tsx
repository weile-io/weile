import { useEffect, useState } from 'react';
import type { BackupInfo, BackupReason, BackupStatus, WeileApi } from '../api/types';
import { formatDay, formatTime } from '../lib/time';
import { keepForReload } from '../lib/afterReload';
import { replacingLibrary } from '../lib/libraryReplaced';
import { useSync } from '../lib/sync';
import { dateLocale, t } from '../i18n';

const REASON: Record<BackupReason, string> = {
  daily: 'täglich',
  beforeMigration: 'vor Aktualisierung',
  beforeRestore: 'vor Wiederherstellung',
  manual: 'von Hand',
  beforeMove: 'vor Umzug/Wechsel',
  beforeSync: 'vor Sync',
};

/** Für den Hinweis nach dem Neuladen: Das Wiederherstellen hat Sync ausgeschaltet. */
export const RESTORED = 'weile-restored';

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toLocaleString(dateLocale(), { maximumFractionDigits: 1 })} MB`;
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
  // Die Sicherung läuft danach als neues Gerät ohne Kopplungen.
  const { status: sync } = useSync(api);
  const leaves = !!sync?.available && sync.peers.length > 0;
  /** Ist die Sicherung, nach der gefragt wird, eine andere Bibliothek? `null`: noch nicht bekannt. */
  const [other, setOther] = useState<boolean | null>(null);
  useEffect(() => {
    setOther(null);
    if (!leaves || confirm === null) return;
    let alive = true;
    // Lässt sie sich nicht lesen, sagt das Wiederherstellen selbst, was los ist.
    api.backupIsOtherLibrary(confirm).then(
      (o) => alive && setOther(o),
      () => {},
    );
    return () => {
      alive = false;
    };
  }, [api, leaves, confirm]);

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
        <p className="wl-hint">{t('Backups gibt es nur in der Desktop-App.')}</p>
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
      const stops = !!sync?.available && (sync.enabled || leaves);
      await replacingLibrary(api, () => api.restoreBackup(fileName));
      if (stops) keepForReload(RESTORED, true);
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
                {t('Letztes Backup:')} <strong>{when(latest)}</strong> ({t('{reason}, geprüft', { reason: t(REASON[latest.reason]) })})
              </>
            ) : (
              t('Noch kein Backup.')
            )}{' '}
            <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.backupNow())}>
              {t('Jetzt sichern')}
            </button>
          </p>
          <div className="wl-help__quickstate">
            <span className="wl-hint">{t('Ort:')}</span>
            <code className="wl-help__token">{status.dir}</code>
            <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.chooseBackupDir())}>
              {t('Ordner wählen …')}
            </button>
            {!status.isDefault && (
              <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.resetBackupDir())}>
                {t('Standard')}
              </button>
            )}
          </div>
          <p className="wl-hint">
            {t('Automatisch einmal am Tag und vor jeder Aktualisierung der Datenbank. Aufbewahrt werden die letzten 7 Tage, 4 Wochen und 12 Monate. Ein Backup auf derselben Festplatte schützt nicht vor deren Ausfall. Endgültig Gelöschtes steckt noch in älteren Backups, bis diese wegfallen.')}
          </p>
          <SecondLocation status={status} busy={busy} run={run} api={api} />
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
              {t('Meldungen ausblenden')}
            </button>
          )}
          {status.backups.length > 0 && (
            <details className="wl-help__backups" open={page}>
              <summary>{t('Alle Backups ({n})', { n: status.backups.length })}</summary>
              <ul className="wl-help__backuplist">
                {status.backups.map((b) => (
                  <li key={b.fileName}>
                    <span>
                      {when(b)} · {t(REASON[b.reason])} · {formatSize(b.size)}
                    </span>
                    {confirm === b.fileName ? (
                      <span className="wl-confirm" role="group" aria-label={t('Wiederherstellen bestätigen')}>
                        <span className="wl-hint">{t('Aktuellen Stand vorher sichern und diesen zurückholen?')}</span>
                        {leaves && (
                          <span className="wl-help__leaves" role="note">
                            {other === null
                              ? t('Dieses Gerät verlässt dabei den Verbund.')
                              : other
                                ? t('Dieses Gerät verlässt dabei den Verbund. Diese Sicherung ist eine andere Bibliothek als die der anderen Geräte. Willst du danach wieder abgleichen, geht nur Beitreten: Die Bibliothek eines der Geräte ersetzt dann die hier.')
                                : t('Dieses Gerät verlässt dabei den Verbund. „Wieder verbinden“ holt danach auch das Neuere zurück.')}
                          </span>
                        )}
                        <button type="button" className="wl-btn wl-btn--small wl-btn--danger" disabled={busy} onClick={() => void restore(b.fileName)}>
                          {t('Ja, wiederherstellen')}
                        </button>
                        <button type="button" className="wl-btn wl-btn--small" onClick={() => setConfirm(null)}>
                          {t('Abbrechen')}
                        </button>
                      </span>
                    ) : (
                      <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => setConfirm(b.fileName)}>
                        {t('Wiederherstellen …')}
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

/** Zweiter Sicherungsort: Kopie jeder Sicherung, z. B. in einem Cloud-Ordner (Schutz bei Plattenausfall). */
function SecondLocation({
  status,
  busy,
  run,
  api,
}: {
  status: BackupStatus;
  busy: boolean;
  run: (f: () => Promise<BackupStatus | null>) => Promise<void>;
  api: WeileApi;
}) {
  const second = status.second;
  return (
    <div className="wl-help__second" role="group" aria-label={t('Zweiter Sicherungsort')}>
      <h4 className="wl-help__subtitle">{t('Zweiter Sicherungsort')}</h4>
      {second ? (
        <>
          <div className="wl-help__quickstate">
            <code className="wl-help__token">{second.dir}</code>
            <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.chooseSecondBackupDir())}>
              {t('Ändern …')}
            </button>
            <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.resetSecondBackupDir())}>
              {t('Entfernen')}
            </button>
          </div>
          <p className="wl-hint">
            {second.newestAt !== null
              ? t('Letzte Kopie: {when}', { when: `${formatDay(second.newestAt)}, ${formatTime(second.newestAt)}` })
              : t('Noch keine Kopie.')}{' '}
            {second.service && t('Wird von {service} hochgeladen.', { service: second.service })}{' '}
            {t('„Entfernen“ schaltet die Kopie ab. Die Dateien im Ordner bleiben.')}
          </p>
          {second.error && (
            <p className="wl-hint wl-hint--error" role="alert">
              {second.error}
            </p>
          )}
          {second.stale && !second.error && (
            <p className="wl-hint wl-hint--error" role="alert">
              {t('Seit mehr als 3 Tagen keine Kopie am zweiten Sicherungsort.')}
            </p>
          )}
        </>
      ) : (
        <p className="wl-hint">
          {t('Eine geprüfte Kopie jeder Sicherung in einem zweiten Ordner, z. B. in einem Cloud-Ordner oder auf einer anderen Platte. Schützt, wenn die Festplatte ausfällt.')}{' '}
          <button type="button" className="wl-btn wl-btn--small" disabled={busy} onClick={() => void run(() => api.chooseSecondBackupDir())}>
            {t('Zweiten Sicherungsort wählen …')}
          </button>
        </p>
      )}
    </div>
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
