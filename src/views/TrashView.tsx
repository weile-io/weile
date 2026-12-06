import { useCallback, useEffect, useState } from 'react';
import type { ContextApi, DocumentMeta } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { formatDay, formatTime } from '../lib/time';

interface Props {
  api: ContextApi;
  onError: (message: string) => void;
}

/** Bestätigung direkt am Knopf: erster Klick fragt nach, zweiter Klick führt aus. */
type Confirm = { kind: 'purge'; id: string } | { kind: 'empty' } | null;

/** Papierkorb: wiederherstellen oder endgültig löschen (einzeln oder alles). */
export function TrashView({ api, onError }: Props) {
  const [items, setItems] = useState<DocumentMeta[] | null>(null);
  const [confirm, setConfirm] = useState<Confirm>(null);
  const [busy, setBusy] = useState(false);

  const load = useCallback(
    () =>
      api.listTrash().then(
        (d) => setItems([...d].sort((a, b) => (b.deletedAt ?? 0) - (a.deletedAt ?? 0))),
        (e) => onError(`Papierkorb konnte nicht geladen werden: ${String(e)}`),
      ),
    [api, onError],
  );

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

  if (items === null) return <main className="ctx-trash" aria-busy="true" />;

  return (
    <main className="ctx-trash">
      <div className="ctx-trash__head">
        <h1 className="ctx-trash__title">Papierkorb</h1>
        {items.length > 0 &&
          (confirm?.kind === 'empty' ? (
            <span className="ctx-confirm" role="group" aria-label="Papierkorb leeren bestätigen">
              <span>Alle {items.length} endgültig löschen?</span>
              <button type="button" className="ctx-btn ctx-btn--danger" disabled={busy} onClick={() => void act(() => api.emptyTrash(), 'Leeren fehlgeschlagen')}>
                Ja, endgültig löschen
              </button>
              <button type="button" className="ctx-btn" onClick={() => setConfirm(null)}>
                Abbrechen
              </button>
            </span>
          ) : (
            <button type="button" className="ctx-btn" onClick={() => setConfirm({ kind: 'empty' })}>
              Papierkorb leeren
            </button>
          ))}
      </div>
      <p className="ctx-hint">
        Endgültig gelöschte Dokumente werden samt Historie aus der Datenbank entfernt. Sicherungskopien der Datenbankdatei
        sind davon nicht betroffen.
      </p>
      {items.length === 0 ? (
        <p className="ctx-hint">Der Papierkorb ist leer.</p>
      ) : (
        <ul className="ctx-trash__list">
          {items.map((m) => (
            <li key={m.id} className="ctx-trash__item">
              <span className="ctx-trash__main">
                <span className="ctx-entry__title">{cardTitle(m)}</span>
                <span className="ctx-entry__snippet">
                  {formatDay(m.anchorAt)} · {formatTime(m.anchorAt)}
                  {m.deletedAt !== null && ` · gelöscht ${formatDay(m.deletedAt)} ${formatTime(m.deletedAt)}`}
                </span>
              </span>
              {confirm?.kind === 'purge' && confirm.id === m.id ? (
                <span className="ctx-confirm" role="group" aria-label="Endgültig löschen bestätigen">
                  <button type="button" className="ctx-btn ctx-btn--danger" disabled={busy} onClick={() => void act(() => api.purge(m.id), 'Löschen fehlgeschlagen')}>
                    Ja, endgültig löschen
                  </button>
                  <button type="button" className="ctx-btn" onClick={() => setConfirm(null)}>
                    Abbrechen
                  </button>
                </span>
              ) : (
                <span className="ctx-trash__actions">
                  <button type="button" className="ctx-btn" disabled={busy} onClick={() => void act(() => api.restore(m.id), 'Wiederherstellen fehlgeschlagen')}>
                    Wiederherstellen
                  </button>
                  <button type="button" className="ctx-btn" onClick={() => setConfirm({ kind: 'purge', id: m.id })}>
                    Endgültig löschen …
                  </button>
                </span>
              )}
            </li>
          ))}
        </ul>
      )}
    </main>
  );
}
