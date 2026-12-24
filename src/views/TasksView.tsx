import { documentWhen } from '../editor/docLinkStore';
import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { WeileApi, Task, TaskStatus } from '../api/types';
import { cardTitle } from '../components/ContextSidebar';
import { DuePicker } from '../components/DuePicker';
import { Menu } from '../components/Menu';
import { statusParts } from '../lib/blocks';
import { BOARD_COLUMNS, statusLabel, TASK_STATUSES } from '../lib/taskStatus';
import { isTaskSort, PHASE_ORDER, sortTasks, TASK_SORT_SETTING, TASK_SORTS, taskComparator, type TaskSort } from '../lib/taskSort';
import { useMinuteTick } from '../lib/clock';
import { flushAll } from '../lib/pendingSaves';
import { mergeRows, newRow, taskKey as key, type Row } from '../lib/taskRows';
import { keyLabel } from '../lib/keys';
import { dueStatus, formatDay, formatDue, formatTime, localTimeZone, type Due } from '../lib/time';
import { t, tn } from '../i18n';

interface Props {
  api: WeileApi;
  now: () => number;
  /** Dokument öffnen; mit `blockId` direkt zur Aufgabe springen. */
  onOpen: (documentId: string, blockId?: string) => void;
  /** Dialog „Neue Aufgabe“ öffnen. */
  onNewTask: () => void;
  onError: (message: string) => void;
}

const SORT_LABELS: Record<TaskSort, string> = {
  due: 'Nach Fälligkeit',
  newest: 'Neueste Dokumente zuerst',
  oldest: 'Älteste Dokumente zuerst',
  phase: 'Nach Phase',
};

const dueOf = (t: Task): Due | null => (t.dueAt === null ? null : { at: t.dueAt, allDay: t.dueAllDay });

const SECTIONS = [
  ['overdue', 'Überfällig'],
  ['today', 'Heute'],
  ['later', 'Demnächst'],
] as const;

/** Ansicht der Aufgaben; gemerkt in den Einstellungen. */
type Layout = 'list' | 'board';
export const LAYOUT_SETTING = 'tasks.layout';
/** Eingeklappte Abschnitte (`due:…`, `phase:…`) und Dokumente (`doc:<id>`) der Liste. */
export const COLLAPSED_SETTING = 'tasks.collapsed';

/** Typ der Drag-Daten einer Karte auf dem Board. */
const DRAG_TYPE = 'application/x-weile-task';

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
export function TasksView({ api, now, onOpen, onNewTask, onError }: Props) {
  const [rows, setRows] = useState<Row[] | null>(null);
  useMinuteTick(); // Gruppen (Überfällig/Heute/Demnächst) auch nach Mitternacht richtig
  const [showDone, setShowDone] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [layout, setLayout] = useState<Layout>('list');
  const [archived, setArchived] = useState<Task[] | null>(null);
  const [showArchive, setShowArchive] = useState(false);
  const [dropTarget, setDropTarget] = useState<TaskStatus | null>(null);
  const [sort, setSort] = useState<TaskSort>('due');
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());
  const [collapsedLoaded, setCollapsedLoaded] = useState(false);

  useEffect(() => {
    let alive = true;
    api.getSetting<Layout>(LAYOUT_SETTING).then(
      (l) => alive && (l === 'board' || l === 'list') && setLayout(l),
      () => {},
    );
    api.getSetting(TASK_SORT_SETTING).then(
      (v) => alive && isTaskSort(v) && setSort(v),
      () => {},
    );
    api.getSetting(COLLAPSED_SETTING).then(
      (v) => {
        if (!alive) return;
        if (Array.isArray(v)) setCollapsed(new Set(v.filter((x): x is string => typeof x === 'string')));
        setCollapsedLoaded(true);
      },
      () => {},
    );
    return () => {
      alive = false;
    };
  }, [api]);

  // Aufräumen: eingeklappte Dokumente ohne Aufgaben (gelöscht, im Papierkorb oder alles erledigt
  // und archiviert) vergessen, damit die Einstellung nicht wächst. Einmal je Öffnen der Ansicht.
  const [pruned, setPruned] = useState(false);
  useEffect(() => {
    if (pruned || rows === null || !collapsedLoaded) return;
    setPruned(true);
    const docs = new Set(rows.map((r) => r.documentId));
    const keep = [...collapsed].filter((k) => !k.startsWith('doc:') || docs.has(k.slice(4)));
    if (keep.length === collapsed.size) return;
    setCollapsed(new Set(keep));
    api.setSetting(COLLAPSED_SETTING, keep).catch(() => {});
  }, [api, pruned, rows, collapsed, collapsedLoaded]);

  const toggleCollapsed = (k: string) =>
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (!next.delete(k)) next.add(k);
      api.setSetting(COLLAPSED_SETTING, [...next]).catch(() => {});
      return next;
    });

  const chooseSort = (v: TaskSort) => {
    setSort(v);
    api.setSetting(TASK_SORT_SETTING, v).catch(() => {});
  };

  const chooseLayout = (l: Layout) => {
    setLayout(l);
    api.setSetting(LAYOUT_SETTING, l).catch(() => {});
  };

  const loadArchive = () =>
    api.listArchivedTasks().then(setArchived, (e) => onError(t('Archiv konnte nicht geladen werden: {e}', { e: String(e) })));

  useEffect(() => {
    let alive = true;
    // Erst ausstehende Änderungen (z. B. aus dem gerade verlassenen Dokument) abwarten.
    flushAll()
      .then(() => api.listTasks(true))
      .then(
        (tasks) => alive && setRows(tasks.map(newRow)),
        (e) => onError(t('Aufgaben konnten nicht geladen werden: {e}', { e: String(e) })),
      );
    return () => {
      alive = false;
    };
  }, [api, onError]);

  // Änderungen von anderswo (anderes Gerät, Agent) einarbeiten, aber nicht, während hier etwas geändert wird: Was dann
  // geladen ist, kann älter sein als die eigene Änderung.
  const hands = useRef({ loaded: false, busy: false, archive: false });
  hands.current = { loaded: rows !== null, busy: busy !== null || editing !== null, archive: archived !== null };
  const own = useRef(0); // zählt, was hier begonnen und beendet wurde
  useEffect(() => {
    own.current++;
  }, [busy, editing]);
  const reload = useRef({ wanted: false, running: false });
  const follow = useCallback(async () => {
    const state = reload.current;
    if (state.running) return;
    state.running = true;
    while (state.wanted && hands.current.loaded && !hands.current.busy) {
      state.wanted = false;
      const before = own.current;
      try {
        const [tasks, archive] = await Promise.all([api.listTasks(true), hands.current.archive ? api.listArchivedTasks() : null]);
        if (hands.current.busy || own.current !== before || state.wanted) {
          state.wanted = true;
          continue;
        }
        setRows((rs) => rs && mergeRows(rs, tasks));
        if (archive) setArchived(archive);
      } catch (e) {
        onError(t('Aufgaben konnten nicht geladen werden: {e}', { e: String(e) }));
      }
    }
    state.running = false;
  }, [api, onError]);
  useEffect(
    () =>
      api.onDocumentsChanged(() => {
        reload.current.wanted = true;
        void follow();
      }),
    [api, follow],
  );
  const free = rows !== null && busy === null && editing === null;
  useEffect(() => {
    if (free) void follow();
  }, [free, follow]);

  const toggle = async (row: Row) => {
    const checked = !row.checked;
    setBusy(key(row));
    try {
      await api.setTaskChecked(row.documentId, row.blockId, checked);
      const status: TaskStatus = checked ? 'closed' : 'open';
      setRows((rs) => rs && rs.map((r) => (key(r) === key(row) ? { ...r, checked, status, checkedAt: checked ? now() : null } : r)));
    } catch (e) {
      onError(t('Aufgabe nicht geändert: {e}', { e: String(e) }));
    } finally {
      setBusy(null);
    }
  };

  const changeDue = async (row: Row, due: Due | null) => {
    setEditing(null);
    setBusy(key(row));
    try {
      await api.setTaskDue(row.documentId, row.blockId, due && { ...due, tz: localTimeZone() });
      setRows((rs) => rs && rs.map((r) => (key(r) === key(row) ? { ...r, dueAt: due?.at ?? null, dueAllDay: due?.allDay ?? false } : r)));
    } catch (e) {
      onError(t('Fälligkeit nicht geändert: {e}', { e: String(e) }));
    } finally {
      setBusy(null);
    }
  };

  /** Phase ändern (Board, Menü einer Karte, Archiv). Archivierte verschwinden vom Board ins Archiv. */
  const changeStatus = async (task: Task, status: TaskStatus) => {
    if (task.status === status) return;
    setBusy(key(task));
    try {
      await api.setTaskStatus(task.documentId, task.blockId, status);
      const { checked } = statusParts(status);
      const checkedAt = checked ? (task.checked ? task.checkedAt : now()) : null;
      const moved = { ...task, status, checked, checkedAt };
      setRows((rs) => {
        if (!rs) return rs;
        const rest = rs.filter((r) => key(r) !== key(task));
        if (status === 'archived') return rest;
        const row: Row = { ...moved, wasDone: (task as Partial<Row>).wasDone ?? checked, wasStatus: (task as Partial<Row>).wasStatus ?? status };
        return rs.some((r) => key(r) === key(task)) ? rs.map((r) => (key(r) === key(task) ? row : r)) : [...rest, row];
      });
      setArchived((as) => {
        if (!as) return as;
        const rest = as.filter((a) => key(a) !== key(task));
        return status === 'archived' ? [moved, ...rest] : rest;
      });
    } catch (e) {
      onError(t('Aufgabe nicht geändert: {e}', { e: String(e) }));
    } finally {
      setBusy(null);
    }
  };

  const archiveClosed = async () => {
    setBusy('*');
    try {
      await api.archiveClosedTasks();
      setRows((rs) => rs && rs.filter((r) => r.status !== 'closed'));
      if (archived) await loadArchive();
    } catch (e) {
      onError(t('Aufgaben nicht archiviert: {e}', { e: String(e) }));
    } finally {
      setBusy(null);
    }
  };

  if (rows === null) return <main className="wl-tasks" aria-busy="true" />;

  const nowMs = now();
  const open = rows.filter((r) => !r.wasDone);
  const done = rows.filter((r) => r.wasDone);
  const remaining = open.filter((r) => !r.checked).length;
  const withDue = open.filter((r) => r.dueAt !== null).sort((a, b) => a.dueAt! - b.dueAt!);
  const withoutDue = open.filter((r) => r.dueAt === null);

  const dueButton = (r: Row) => {
    const due = dueOf(r);
    return (
      <button
        type="button"
        className={due ? `wl-due wl-due--${r.checked ? 'done' : dueStatus(due, nowMs)}` : 'wl-due wl-due--add'}
        aria-label={due ? t('Fällig {due} – ändern', { due: formatDue(due, nowMs) }) : t('Fälligkeit setzen für „{text}“', { text: r.text })}
        aria-expanded={editing === key(r)}
        disabled={busy === key(r)}
        onClick={() => setEditing((k) => (k === key(r) ? null : key(r)))}
      >
        📅 {due ? formatDue(due, nowMs) : t('Fällig …')}
      </button>
    );
  };

  const item = (r: Row, withDocument: boolean) => (
    <li key={key(r)} className={r.checked ? 'wl-task wl-task--done' : 'wl-task'}>
      <span className="wl-task__label">
        <input
          type="checkbox"
          aria-label={r.text || t('(leere Aufgabe)')}
          checked={r.checked}
          disabled={busy === key(r)}
          onChange={() => void toggle(r)}
        />
        <button type="button" className="wl-task__text" title={t('Im Dokument zeigen')} onClick={() => onOpen(r.documentId, r.blockId)}>
          {r.text || <em className="wl-hint">{t('(leere Aufgabe)')}</em>}
        </button>
        {sort !== 'phase' && (r.status === 'inProgress' || r.status === 'pending') && <span className={`wl-status wl-status--${r.status}`}>{statusLabel(r.status)}</span>}
      </span>
      {!r.wasDone && dueButton(r)}
      {editing === key(r) && (
        <div className="wl-task__picker">
          <DuePicker
            value={dueOf(r)}
            now={now}
            onApply={(d) => void changeDue(r, d)}
            onRemove={r.dueAt !== null ? () => void changeDue(r, null) : undefined}
            onCancel={() => setEditing(null)}
          />
        </div>
      )}
      {withDocument && (
        <button type="button" className="wl-task__doc" onClick={() => onOpen(r.documentId)}>
          {cardTitle(r.document)}
          {r.checkedAt !== null && ` · ${t('erledigt {when}', { when: `${formatDay(r.checkedAt)} ${formatTime(r.checkedAt)}` })}`}
        </button>
      )}
    </li>
  );

  const isOpen = (k: string) => !collapsed.has(k);

  /** Pfeil zum Ein-/Ausklappen; `label` benennt, was geklappt wird. */
  const toggleButton = (k: string, label: string) => (
    <button
      type="button"
      className="wl-tasks__toggle"
      aria-expanded={isOpen(k)}
      aria-label={isOpen(k) ? t('„{name}“ einklappen', { name: label }) : t('„{name}“ ausklappen', { name: label })}
      onClick={() => toggleCollapsed(k)}
    >
      {isOpen(k) ? '▾' : '▸'}
    </button>
  );

  /** Aufgaben je Dokument: schmale Kopfzeile (einklappbar, Anzahl), darunter die Aufgaben. */
  const byDocGroups = (rs: Row[]) =>
    byDocument(rs).map((group) => {
      const doc = group[0].document;
      const k = `doc:${doc.id}`;
      // Notiz ohne Titel, die nur aus dieser Aufgabe besteht (z. B. über „Neue Aufgabe“): Der
      // Textanfang wäre derselbe Text wie die Aufgabe darunter.
      const same = !doc.title.trim() && group.length === 1 && cardTitle(doc).trim() === group[0].text.trim();
      const title = same ? t('Notiz') : cardTitle(doc);
      return (
        <section key={group[0].documentId} className="wl-tasks__group" aria-label={title}>
          <div className="wl-tasks__grouphead">
            {toggleButton(k, title)}
            <button type="button" className="wl-tasks__doc" onClick={() => onOpen(doc.id)} title={t('Dokument öffnen')}>
              <span className="wl-entry__title">{title}</span>
              <span className="wl-entry__snippet">{documentWhen(doc)}</span>
            </button>
            {!isOpen(k) && <span className="wl-tasks__count">{tn(group.length, '1 Aufgabe', '{n} Aufgaben')}</span>}
          </div>
          {isOpen(k) && <ul className="wl-tasks__list">{group.map((r) => item(r, false))}</ul>}
        </section>
      );
    });

  /** Abschnitt mit Überschrift, Anzahl und Einklappen; Inhalt in einer gemeinsamen Fläche. */
  const section = (k: string, label: string, count: number, body: ReactNode, className = '') => (
    <section key={k} className={`wl-tasks__section ${className}`.trim()} aria-label={label}>
      <h2 className="wl-tasks__heading">
        <button type="button" className="wl-tasks__headbtn" aria-expanded={isOpen(k)} onClick={() => toggleCollapsed(k)}>
          <span className="wl-tasks__arrow" aria-hidden="true">
            {isOpen(k) ? '▾' : '▸'}
          </span>
          {label} <span className="wl-tasks__count">{count}</span>
        </button>
      </h2>
      {isOpen(k) && <div className="wl-tasks__card">{body}</div>}
    </section>
  );

  const emptyHint = (
    <p className="wl-hint">
      {t('Keine offenen Aufgaben. Oben eine eintippen, oder im Editor')} <kbd>/</kbd>{' '}
      {t('tippen und „Checkliste“ wählen.')}
    </p>
  );

  const doneSection = () =>
    done.length > 0 && (
      <section className="wl-tasks__done">
        <button type="button" className="wl-btn wl-btn--quiet" aria-expanded={showDone} onClick={() => setShowDone((s) => !s)}>
          {showDone ? '▾' : '▸'} {t('Erledigt ({n})', { n: done.length })}
        </button>
        {showDone && <ul className="wl-tasks__list">{done.map((r) => item(r, true))}</ul>}
      </section>
    );

  /** Liste bei „Neueste/Älteste Dokumente zuerst“ und „Nach Phase“ (ohne Fälligkeits-Abschnitte). */
  const sortedList = () => {
    const sorted = sortTasks(open, sort === 'phase' ? 'newest' : sort);
    return (
      <>
        {open.length === 0
          ? emptyHint
          : sort === 'phase'
            ? PHASE_ORDER.map((phase) => {
                const rs = sorted.filter((r) => r.wasStatus === phase);
                return rs.length > 0 && section(`phase:${phase}`, statusLabel(phase), rs.length, byDocGroups(rs), `wl-tasks__section--${phase}`);
              })
            : <div className="wl-tasks__card">{byDocGroups(sorted)}</div>}
        {doneSection()}
      </>
    );
  };

  const dueList = () => (
    <>
      {SECTIONS.map(([status, label]) => {
        const group = withDue.filter((r) => dueStatus(dueOf(r)!, nowMs) === status);
        return (
          group.length > 0 &&
          section(`due:${status}`, t(label), group.length, <ul className="wl-tasks__list">{group.map((r) => item(r, true))}</ul>, `wl-tasks__section--${status}`)
        );
      })}
      {open.length === 0
        ? emptyHint
        : withoutDue.length > 0 &&
          (withDue.length > 0
            ? section('due:none', t('Ohne Fälligkeit'), withoutDue.length, byDocGroups(withoutDue))
            : <div className="wl-tasks__card">{byDocGroups(withoutDue)}</div>)}
      {doneSection()}
    </>
  );

  const list = () => (sort === 'due' ? dueList() : sortedList());

  const card = (r: Row) => {
    const due = dueOf(r);
    return (
      <li
        key={key(r)}
        className={r.checked ? 'wl-bcard wl-bcard--done' : 'wl-bcard'}
        draggable={busy !== key(r)}
        onDragStart={(e) => {
          e.dataTransfer.setData(DRAG_TYPE, key(r));
          e.dataTransfer.effectAllowed = 'move';
        }}
        onDragEnd={() => setDropTarget(null)}
      >
        <button type="button" className="wl-bcard__text" title={t('Im Dokument zeigen')} onClick={() => onOpen(r.documentId, r.blockId)}>
          {r.text || <em className="wl-hint">{t('(leere Aufgabe)')}</em>}
        </button>
        <div className="wl-bcard__meta">
          <button type="button" className="wl-task__doc" onClick={() => onOpen(r.documentId)}>
            {cardTitle(r.document)}
          </button>
          {due && !r.checked && <span className={`wl-due wl-due--${dueStatus(due, nowMs)}`}>📅 {formatDue(due, nowMs)}</span>}
          <Menu
            label={t('Status von „{text}“ ändern', { text: r.text || t('(leere Aufgabe)') })}
            className="wl-btn wl-btn--quiet wl-bcard__menu"
            items={TASK_STATUSES.filter((s) => s !== r.status).map((s) => ({
              label: s === 'archived' ? t('Archivieren') : t('Nach „{status}“', { status: statusLabel(s) }),
              run: () => void changeStatus(r, s),
            }))}
          />
        </div>
      </li>
    );
  };

  const board = () => {
    const closed = rows.filter((r) => r.status === 'closed').sort((a, b) => (b.checkedAt ?? 0) - (a.checkedAt ?? 0));
    return (
      <div className="wl-board">
        {BOARD_COLUMNS.map((col) => {
          const cards = col === 'closed' ? closed : rows.filter((r) => r.status === col).sort(taskComparator(sort));
          return (
            <section
              key={col}
              className={dropTarget === col ? `wl-board__col wl-board__col--${col} wl-board__col--drop` : `wl-board__col wl-board__col--${col}`}
              aria-label={statusLabel(col)}
              onDragOver={(e) => {
                if (!e.dataTransfer.types.includes(DRAG_TYPE)) return;
                e.preventDefault();
                e.dataTransfer.dropEffect = 'move';
                setDropTarget(col);
              }}
              onDragLeave={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDropTarget((d) => (d === col ? null : d));
              }}
              onDrop={(e) => {
                e.preventDefault();
                setDropTarget(null);
                const task = rows.find((r) => key(r) === e.dataTransfer.getData(DRAG_TYPE));
                if (task) void changeStatus(task, col);
              }}
            >
              <h2 className="wl-board__heading">
                {statusLabel(col)} <span className="wl-board__count">{cards.length}</span>
              </h2>
              {col === 'closed' && cards.length > 0 && (
                <button type="button" className="wl-btn wl-btn--quiet wl-board__archive" disabled={busy !== null} onClick={() => void archiveClosed()}>
                  {t('Alle archivieren')}
                </button>
              )}
              <ul className="wl-board__cards">{cards.map(card)}</ul>
            </section>
          );
        })}
      </div>
    );
  };

  return (
    <main className={layout === 'board' ? 'wl-tasks wl-tasks--board' : 'wl-tasks'}>
      <div className="wl-trash__head">
        <h1 className="wl-trash__title">{t('Aufgaben')}</h1>
        <span className="wl-hint" role="status">
          {tn(remaining, '1 offen', '{n} offen')}
        </span>
        <select className="wl-window-select wl-tasks__sort" aria-label={t('Sortierung')} value={sort} onChange={(e) => isTaskSort(e.target.value) && chooseSort(e.target.value)}>
          {TASK_SORTS.map((v) => (
            <option key={v} value={v}>
              {t(SORT_LABELS[v])}
            </option>
          ))}
        </select>
        <div className="wl-segmented" role="group" aria-label={t('Darstellung')}>
          {(
            [
              ['list', t('Liste')],
              ['board', t('Board')],
            ] as const
          ).map(([l, label]) => (
            <button key={l} type="button" className="wl-segmented__btn" aria-pressed={layout === l} onClick={() => chooseLayout(l)}>
              {label}
            </button>
          ))}
        </div>
        <button
          type="button"
          className="wl-btn wl-btn--primary wl-btn--small"
          onClick={onNewTask}
          title={t('Neue Aufgabe ({key})', { key: keyLabel('Mod+Shift+N') })}
        >
          {t('+ Aufgabe')}
        </button>
      </div>
      {layout === 'board' ? board() : list()}
      <section className="wl-tasks__done">
        <button
          type="button"
          className="wl-btn wl-btn--quiet"
          aria-expanded={showArchive}
          onClick={() => {
            if (!showArchive && archived === null) void loadArchive();
            setShowArchive((s) => !s);
          }}
        >
          {showArchive ? '▾' : '▸'} {archived === null ? t('Archiv') : t('Archiv ({n})', { n: archived.length })}
        </button>
        {showArchive && archived !== null && (
          archived.length === 0 ? (
            <p className="wl-hint">{t('Noch nichts archiviert. Erledigte Aufgaben lassen sich auf dem Board archivieren.')}</p>
          ) : (
            <ul className="wl-tasks__list">
              {archived.map((a) => (
                <li key={key(a)} className="wl-task wl-task--done">
                  <span className="wl-task__label">
                    <button type="button" className="wl-task__text" title={t('Im Dokument zeigen')} onClick={() => onOpen(a.documentId, a.blockId)}>
                      {a.text || <em className="wl-hint">{t('(leere Aufgabe)')}</em>}
                    </button>
                  </span>
                  <button type="button" className="wl-task__doc" onClick={() => onOpen(a.documentId)}>
                    {cardTitle(a.document)}
                  </button>
                  <button
                    type="button"
                    className="wl-btn wl-btn--quiet"
                    disabled={busy === key(a)}
                    aria-label={t('„{text}“ wiederherstellen', { text: a.text || t('(leere Aufgabe)') })}
                    onClick={() => void changeStatus(a, 'closed')}
                  >
                    {t('Wiederherstellen')}
                  </button>
                </li>
              ))}
            </ul>
          )
        )}
      </section>
    </main>
  );
}
