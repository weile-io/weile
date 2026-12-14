import { useCallback, useEffect, useState } from 'react';
import type { WeileApi, DocumentMeta, Person } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { personSubtitle } from '../lib/people';
import { formatDay, formatTime } from '../lib/time';

interface Props {
  api: WeileApi;
  onError: (message: string) => void;
}

/** Bestätigung direkt am Knopf: erster Klick fragt nach, zweiter Klick führt aus. */
type Confirm = { kind: 'purge'; id: string } | { kind: 'purge-person'; id: string } | { kind: 'empty' } | null;

/** Papierkorb: Dokumente und Personen wiederherstellen oder endgültig löschen (einzeln oder alles). */
export function TrashView({ api, onError }: Props) {
  const [items, setItems] = useState<DocumentMeta[] | null>(null);
  const [people, setPeople] = useState<Person[]>([]);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(
    () =>
      Promise.all([api.listTrash(), api.listTrashedPeople()]).then(
        ([d, p]) => {
          setItems([...d].sort((a, b) => (b.deletedAt ?? 0) - (a.deletedAt ?? 0)));
          setPeople(p);
        },
        (e) => onError(`Papierkorb konnte nicht geladen werden: ${String(e)}`),
      ),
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

  const act = async (what: () => Promise<unknown>, failure: string) => {
    setBusy(true);
    try {
      await what();
    } catch (e) {
      onError(`${failure}: ${String(e)}`);
    } finally {
      setConfirm(null);
      setBusy(false);
      await load();
    }
  };

  if (items === null) return <main className="wl-trash" aria-busy="true" />;

  return (
    <main className="wl-trash">
      <div className="wl-trash__head">
        <h1 className="wl-trash__title">Papierkorb</h1>
        {total > 0 &&
          (confirm?.kind === 'empty' ? (
            <span className="wl-confirm" role="group" aria-label="Papierkorb leeren bestätigen">
              <span>Alle {total} endgültig löschen?</span>
              <button type="button" className="wl-btn wl-btn--danger" disabled={busy} onClick={() => void act(emptyAll, 'Leeren fehlgeschlagen')}>
                Ja, endgültig löschen
              </button>
              <button type="button" className="wl-btn" onClick={() => setConfirm(null)}>
                Abbrechen
              </button>
            </span>
          ) : (
            <button type="button" className="wl-btn" onClick={() => setConfirm({ kind: 'empty' })}>
              Papierkorb leeren
            </button>
          ))}
      </div>
      <p className="wl-hint">
        Endgültig gelöschte Dokumente und Personen werden samt Historie aus der Datenbank entfernt. Sicherungskopien der
        Datenbankdatei sind davon nicht betroffen.
      </p>
      {total === 0 ? (
        <p className="wl-hint">Der Papierkorb ist leer.</p>
      ) : items.length === 0 ? null : (
        <ul className="wl-trash__list">
          {items.map((m) => (
            <li key={m.id} className="wl-trash__item">
              <span className="wl-trash__main">
                <span className="wl-entry__title">{cardTitle(m)}</span>
                <span className="wl-entry__snippet">
                  {formatDay(m.anchorAt)} · {formatTime(m.anchorAt)}
                  {m.deletedAt !== null && ` · gelöscht ${formatDay(m.deletedAt)} ${formatTime(m.deletedAt)}`}
                </span>
              </span>
              {confirm?.kind === 'purge' && confirm.id === m.id ? (
                <span className="wl-confirm" role="group" aria-label="Endgültig löschen bestätigen">
                  <button type="button" className="wl-btn wl-btn--danger" disabled={busy} onClick={() => void act(() => api.purge(m.id), 'Löschen fehlgeschlagen')}>
                    Ja, endgültig löschen
                  </button>
                  <button type="button" className="wl-btn" onClick={() => setConfirm(null)}>
                    Abbrechen
                  </button>
                </span>
              ) : (
                <span className="wl-trash__actions">
                  <button type="button" className="wl-btn" disabled={busy} onClick={() => void act(() => api.restore(m.id), 'Wiederherstellen fehlgeschlagen')}>
                    Wiederherstellen
                  </button>
                  <button type="button" className="wl-btn" onClick={() => setConfirm({ kind: 'purge', id: m.id })}>
                    Endgültig löschen …
                  </button>
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
      {people.length > 0 && (
        <section aria-label="Personen im Papierkorb">
          <h2 className="wl-day">Personen</h2>
          <ul className="wl-trash__list">
            {people.map((p) => (
              <li key={p.id} className="wl-trash__item">
                <span className="wl-trash__main">
                  <span className="wl-entry__title">{p.displayName}</span>
                  <span className="wl-entry__snippet">
                    {[personSubtitle(p), p.deletedAt !== null ? `gelöscht ${formatDay(p.deletedAt)} ${formatTime(p.deletedAt)}` : ''].filter(Boolean).join(' · ')}
                  </span>
                </span>
                {confirm?.kind === 'purge-person' && confirm.id === p.id ? (
                  <span className="wl-confirm" role="group" aria-label="Endgültig löschen bestätigen">
                    <button type="button" className="wl-btn wl-btn--danger" disabled={busy} onClick={() => void act(() => api.purgePerson(p.id), 'Löschen fehlgeschlagen')}>
                      Ja, endgültig löschen
                    </button>
                    <button type="button" className="wl-btn" onClick={() => setConfirm(null)}>
                      Abbrechen
                    </button>
                  </span>
                ) : (
                  <span className="wl-trash__actions">
                    <button type="button" className="wl-btn" disabled={busy} onClick={() => void act(() => api.restorePerson(p.id), 'Wiederherstellen fehlgeschlagen')}>
                      Wiederherstellen
                    </button>
                    <button type="button" className="wl-btn" onClick={() => setConfirm({ kind: 'purge-person', id: p.id })}>
                      Endgültig löschen …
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
