import { documentWhen } from '../editor/docLinkStore';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { WeileApi, DocumentMeta, Person } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { personSubtitle } from '../lib/people';
import { formatDay, formatTime } from '../lib/time';
import { t } from '../i18n';

interface Props {
  api: WeileApi;
  onError: (message: string) => void;
  /** Hier wurde etwas wiederhergestellt oder endgültig gelöscht. */
  onChanged?: () => void;
}

/** Bestätigung direkt am Knopf: erster Klick fragt nach, zweiter Klick führt aus. */
type Confirm = { kind: 'purge'; id: string } | { kind: 'purge-person'; id: string } | { kind: 'empty' } | null;

/** Papierkorb: Dokumente und Personen wiederherstellen oder endgültig löschen (einzeln oder alles). */
export function TrashView({ api, onError, onChanged }: Props) {
  const [items, setItems] = useState<DocumentMeta[] | null>(null);
  const [people, setPeople] = useState<Person[]>([]);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [busy, setBusy] = useState(false);

  const asked = useRef(0);
  const load = useCallback(
    () => {
      const mine = ++asked.current;
      return Promise.all([api.listTrash(), api.listTrashedPeople()]).then(
        ([d, p]) => {
          if (mine !== asked.current) return; // Es ist schon Neueres unterwegs.
          setItems([...d].sort((a, b) => (b.deletedAt ?? 0) - (a.deletedAt ?? 0)));
          setPeople(p);
        },
        (e) => onError(t('Papierkorb konnte nicht geladen werden: {e}', { e: String(e) })),
      );
    },
    [api, onError],
  );
  /** Papierkorb leeren: Dokumente und Personen. */
  const emptyAll = async () => {
    await api.emptyTrash();
    for (const p of people) await api.purgePerson(p.id);
  };
  const total = (items?.length ?? 0) + people.length;

  useEffect(() => {
    void load();
  }, [load]);
  useEffect(() => api.onDocumentsChanged(() => void load()), [api, load]);

  const act = async (what: () => Promise<unknown>, failure: string) => {
    setBusy(true);
    try {
      await what();
    } catch (e) {
      onError(t(failure, { e: String(e) }));
    } finally {
      setConfirm(null);
      setBusy(false);
      onChanged?.();
      await load();
    }
  };

  if (items === null) return <main className="wl-trash" aria-busy="true" />;

  return (
    <main className="wl-trash">
      <div className="wl-trash__head">
        <h1 className="wl-trash__title">{t('Papierkorb')}</h1>
        {total > 0 &&
          (confirm?.kind === 'empty' ? (
            <span className="wl-confirm" role="group" aria-label={t('Papierkorb leeren bestätigen')}>
              <span>{t('Alle {n} endgültig löschen?', { n: total })}</span>
              <button type="button" className="wl-btn wl-btn--danger" disabled={busy} onClick={() => void act(emptyAll, 'Leeren fehlgeschlagen: {e}')}>
                {t('Ja, endgültig löschen')}
              </button>
              <button type="button" className="wl-btn" onClick={() => setConfirm(null)}>
                {t('Abbrechen')}
              </button>
            </span>
          ) : (
            <button type="button" className="wl-btn" onClick={() => setConfirm({ kind: 'empty' })}>
              {t('Papierkorb leeren')}
            </button>
          ))}
      </div>
      <p className="wl-hint">
        {t(
          'Endgültig gelöschte Dokumente und Personen werden samt Historie aus der Datenbank entfernt. Sicherungskopien der Datenbankdatei sind davon nicht betroffen.',
        )}
      </p>
      {total === 0 ? (
        <p className="wl-hint">{t('Der Papierkorb ist leer.')}</p>
      ) : items.length === 0 ? null : (
        <ul className="wl-trash__list">
          {items.map((m) => (
            <li key={m.id} className="wl-trash__item">
              <span className="wl-trash__main">
                <span className="wl-entry__title">{cardTitle(m)}</span>
                <span className="wl-entry__snippet">
                  {documentWhen(m)}
                  {m.deletedAt !== null && ` · ${t('gelöscht {when}', { when: `${formatDay(m.deletedAt)} ${formatTime(m.deletedAt)}` })}`}
                </span>
              </span>
              {confirm?.kind === 'purge' && confirm.id === m.id ? (
                <span className="wl-confirm" role="group" aria-label={t('Endgültig löschen bestätigen')}>
                  <button type="button" className="wl-btn wl-btn--danger" disabled={busy} onClick={() => void act(() => api.purge(m.id), 'Löschen fehlgeschlagen: {e}')}>
                    {t('Ja, endgültig löschen')}
                  </button>
                  <button type="button" className="wl-btn" onClick={() => setConfirm(null)}>
                    {t('Abbrechen')}
                  </button>
                </span>
              ) : (
                <span className="wl-trash__actions">
                  <button type="button" className="wl-btn" disabled={busy} onClick={() => void act(() => api.restore(m.id), 'Wiederherstellen fehlgeschlagen: {e}')}>
                    {t('Wiederherstellen')}
                  </button>
                  <button type="button" className="wl-btn" onClick={() => setConfirm({ kind: 'purge', id: m.id })}>
                    {t('Endgültig löschen …')}
                  </button>
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      {people.length > 0 && (
        <section aria-label={t('Personen im Papierkorb')}>
          <h2 className="wl-day">{t('Personen')}</h2>
          <ul className="wl-trash__list">
            {people.map((p) => (
              <li key={p.id} className="wl-trash__item">
                <span className="wl-trash__main">
                  <span className="wl-entry__title">{p.displayName}</span>
                  <span className="wl-entry__snippet">
                    {[personSubtitle(p), p.deletedAt !== null ? t('gelöscht {when}', { when: `${formatDay(p.deletedAt)} ${formatTime(p.deletedAt)}` }) : ''].filter(Boolean).join(' · ')}
                  </span>
                </span>
                {confirm?.kind === 'purge-person' && confirm.id === p.id ? (
                  <span className="wl-confirm" role="group" aria-label={t('Endgültig löschen bestätigen')}>
                    <button type="button" className="wl-btn wl-btn--danger" disabled={busy} onClick={() => void act(() => api.purgePerson(p.id), 'Löschen fehlgeschlagen: {e}')}>
                      {t('Ja, endgültig löschen')}
                    </button>
                    <button type="button" className="wl-btn" onClick={() => setConfirm(null)}>
                      {t('Abbrechen')}
                    </button>
                  </span>
                ) : (
                  <span className="wl-trash__actions">
                    <button type="button" className="wl-btn" disabled={busy} onClick={() => void act(() => api.restorePerson(p.id), 'Wiederherstellen fehlgeschlagen: {e}')}>
                      {t('Wiederherstellen')}
                    </button>
                    <button type="button" className="wl-btn" onClick={() => setConfirm({ kind: 'purge-person', id: p.id })}>
                      {t('Endgültig löschen …')}
                    </button>
                  </span>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
    </main>
  );
}
