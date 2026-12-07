import { useEffect, useState } from 'react';
import type { ContextApi, Task } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { flushAll } from '../lib/pendingSaves';
import { formatDay, formatTime } from '../lib/time';

interface Props {
  api: ContextApi;
  now: () => number;
  onOpen: (documentId: string) => void;
  onError: (message: string) => void;
}

/** Eine Zeile der Liste. `wasDone` = Stand beim Laden; bestimmt den Abschnitt, damit nichts springt. */
interface Row extends Task {
  wasDone: boolean;
}

const key = (t: Pick<Task, 'documentId' | 'blockId'>) => `${t.documentId}/${t.blockId}`;

/** Gruppiert aufeinanderfolgende Aufgaben desselben Dokuments. */
function byDocument(rows: Row[]): Row[][] {
  const groups: Row[][] = [];
  rows.forEach((r) => {
    const last = groups[groups.length - 1];
    if (last && last[0].documentId === r.documentId) last.push(r);
    else groups.push([r]);
  });
  return groups;
}

/**
 * Aufgaben aus allen Dokumenten. Eine Aufgabe ist ein Checklisten-Block; abhaken hier ändert den
 * Block im Dokument (mit Historie). Abgehakte Aufgaben bleiben bis zum nächsten Öffnen der Ansicht
 * durchgestrichen stehen, damit ein Fehlklick sofort rückgängig gemacht werden kann.
 */
export function TasksView({ api, now, onOpen, onError }: Props) {
  const [rows, setRows] = useState<Row[] | null>(null);
  const [showDone, setShowDone] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    // Erst ausstehende Änderungen (z. B. aus dem gerade verlassenen Dokument) abwarten.
    flushAll()
      .then(() => api.listTasks(true))
      .then(
        (tasks) => alive && setRows(tasks.map((t) => ({ ...t, wasDone: t.checked }))),
        (e) => onError(`Aufgaben konnten nicht geladen werden: ${String(e)}`),
      );
    return () => {
      alive = false;
    };
  }, [api, onError]);

  const toggle = async (row: Row) => {
    const checked = !row.checked;
    setBusy(key(row));
    try {
      await api.setTaskChecked(row.documentId, row.blockId, checked);
      setRows((rs) => rs && rs.map((r) => (key(r) === key(row) ? { ...r, checked, checkedAt: checked ? now() : null } : r)));
    } catch (e) {
      onError(`Aufgabe nicht geändert: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  if (rows === null) return <main className="ctx-tasks" aria-busy="true" />;

  const open = rows.filter((r) => !r.wasDone);
  const done = rows.filter((r) => r.wasDone);
  const remaining = open.filter((r) => !r.checked).length;

  const item = (r: Row, withDocument: boolean) => (
    <li key={key(r)} className={r.checked ? 'ctx-task ctx-task--done' : 'ctx-task'}>
      <label className="ctx-task__label">
        <input type="checkbox" checked={r.checked} disabled={busy === key(r)} onChange={() => void toggle(r)} />
        <span className="ctx-task__text">{r.text || <em className="ctx-hint">(leere Aufgabe)</em>}</span>
      </label>
      {withDocument && (
        <button type="button" className="ctx-task__doc" onClick={() => onOpen(r.documentId)}>
          {cardTitle(r.document)}
          {r.checkedAt !== null && ` · erledigt ${formatDay(r.checkedAt)} ${formatTime(r.checkedAt)}`}
        </button>
      )}
    </li>
  );

  return (
    <main className="ctx-tasks">
      <div className="ctx-trash__head">
        <h1 className="ctx-trash__title">Aufgaben</h1>
        <span className="ctx-hint" role="status">
          {remaining === 1 ? '1 offen' : `${remaining} offen`}
        </span>
      </div>
      {open.length === 0 ? (
        <p className="ctx-hint">
          Keine offenen Aufgaben. Aufgaben entstehen als Checkliste in einem Dokument: im Editor <kbd>/</kbd> tippen und
          „Checkliste“ wählen.
        </p>
      ) : (
        byDocument(open).map((group) => {
          const doc = group[0].document;
          return (
            <section key={group[0].documentId} className="ctx-tasks__group" aria-label={cardTitle(doc)}>
              <button type="button" className="ctx-tasks__doc" onClick={() => onOpen(doc.id)} title="Dokument öffnen">
                <span className="ctx-entry__title">{cardTitle(doc)}</span>
                <span className="ctx-entry__snippet">
                  {formatDay(doc.anchorAt)} · {formatTime(doc.anchorAt)}
                </span>
              </button>
              <ul className="ctx-tasks__list">{group.map((r) => item(r, false))}</ul>
            </section>
          );
        })
      )}
      {done.length > 0 && (
        <section className="ctx-tasks__done">
          <button type="button" className="ctx-btn ctx-btn--quiet" aria-expanded={showDone} onClick={() => setShowDone((s) => !s)}>
            {showDone ? '▾' : '▸'} Erledigt ({done.length})
          </button>
          {showDone && <ul className="ctx-tasks__list">{done.map((r) => item(r, true))}</ul>}
        </section>
      )}
    </main>
  );
}
