import { useEffect, useState } from 'react';
import type { WeileApi, CalendarEvent, DocumentMeta, MentionedPerson, NearDocument, ParallelDocument, SharedSettings } from '../api/types';
import { EventNoteDialog } from './EventNoteDialog';
import { eventKey, eventTime } from '../lib/calendar';
import { docLinkStore, documentLabel, documentWhen, personStore } from '../editor/docLinkStore';
import { useContextMenu } from './ContextMenu';
import { personSubtitle } from '../lib/people';
import { formatDay, formatDelta, formatTime, HOUR } from '../lib/time';
import { TaskBadge } from './TaskBadge';
import { LocalGraph } from './LocalGraph';
import { t } from '../i18n';
import { findUnlinked, linkFirst, type UnlinkedMention } from '../lib/unlinked';
import { useSettingsReload } from '../lib/settingsReload';
import type { EditBlock } from '../editor/Editor';

export const WINDOWS: { hours: number; label: string }[] = [
  { hours: 1, label: '±1 h' },
  { hours: 3, label: '±3 h' },
  { hours: 12, label: '±12 h' },
  { hours: 24, label: '±1 Tag' },
  { hours: 72, label: '±3 Tage' },
  { hours: 168, label: '±1 Woche' },
  { hours: 720, label: '±1 Monat' },
];
export const DEFAULT_WINDOW_HOURS = 12;

interface Props {
  api: WeileApi;
  doc: Pick<DocumentMeta, 'id' | 'anchorAt'> & { kind?: DocumentMeta['kind'] };
  /** Ändert sich nach Speichern/Umdatieren, damit die Abschnitte neu geladen werden. */
  refreshKey: number;
  onOpen: (id: string) => void;
  /** Dokument neben dem aktuellen öffnen (F3); ohne → kein Knopf. */
  onOpenSide?: (id: string) => void;
  onOpenPerson: (id: string) => void;
  /** Rechtsklick: in eigenem Fenster öffnen (nur Desktop). */
  onOpenWindow?: (id: string) => void;
  /** Großen Graphen öffnen, mit diesem Knoten hervorgehoben; ohne → kein Knopf. */
  onOpenGraph?: (focus: string) => void;
  onError: (message: string) => void;
  /** Blockinhalt im offenen Editor ändern; ohne → keine Vorschläge für nicht verlinkte Namen. */
  onEditBlock?: EditBlock;
}

/** Was sich an Firma/Abteilung/Position seit der Ankerzeit geändert hat, z. B. „damals: ACME · Einkauf“. */
export function thenHint(m: MentionedPerson): string | null {
  if (!m.then) return null;
  const now = personSubtitle(m.person);
  const before = personSubtitle(m.then);
  return before !== now ? t('damals: {before}', { before: before || t('ohne Firma') }) : null;
}

/** Ohne Titel steht die Zeit schon in der Meta-Zeile – dann lieber den Textanfang zeigen. */
export const cardTitle = (m: DocumentMeta) =>
  m.title.trim() || (m.snippet ? (m.snippet.length > 60 ? m.snippet.slice(0, 60) + '…' : m.snippet) : documentLabel(m));

const when = (m: DocumentMeta) => documentWhen(m);

/**
 * Seitenleiste im Dokument: zeitlich nah, parallel bearbeitet, Backlinks, erwähnte Personen.
 * Bei einem Thema (ohne Zeitpunkt) stattdessen die Notizen, die darauf verweisen, nach Zeit.
 */
export function ContextSidebar({ api, doc, refreshKey, onOpen, onOpenSide, onOpenWindow, onOpenPerson, onOpenGraph, onError, onEditBlock }: Props) {
  const menu = useContextMenu();
  const [hours, setHours] = useState<number | null>(null);
  const [near, setNear] = useState<NearDocument[]>([]);
  const [parallel, setParallel] = useState<ParallelDocument[]>([]);
  const [backlinks, setBacklinks] = useState<DocumentMeta[]>([]);
  const [people, setPeople] = useState<MentionedPerson[]>([]);
  const [preview, setPreview] = useState<string | null>(null);
  const [unlinked, setUnlinked] = useState<UnlinkedMention[]>([]);
  const [events, setEvents] = useState<CalendarEvent[]>([]);
  const [eventDialog, setEventDialog] = useState<CalendarEvent | null>(null);
  const [calendarVersion, setCalendarVersion] = useState(0);
  useEffect(() => api.onCalendarChanged(() => setCalendarVersion((v) => v + 1)), [api]);
  const [hiddenMap, setHiddenMap] = useState<SharedSettings['unlinkedHidden'] | null>(null);
  const [linking, setLinking] = useState<string | null>(null);
  const canLink = !!onEditBlock;

  const save = useSettingsReload(
    api,
    () => api.sharedSettings(),
    ({ contextWindowHours: h, unlinkedHidden }) => {
      setHours(WINDOWS.some((w) => w.hours === h) ? h : DEFAULT_WINDOW_HOURS);
      setHiddenMap(unlinkedHidden);
    },
    () => {
      setHours((h) => h ?? DEFAULT_WINDOW_HOURS);
      setHiddenMap((m) => m ?? {});
    },
  );
  const notSaved = (e: unknown) => onError(t('Einstellung nicht gespeichert: {e}', { e: String(e) }));

  useEffect(() => {
    if (hours === null) return;
    let alive = true;
    Promise.all([api.near(doc.id, hours * HOUR), api.parallel(doc.id), api.backlinks(doc.id), api.documentPeople(doc.id)])
      .then(([n, p, b, m]) => {
        if (!alive) return;
        docLinkStore.remember([...n, ...p, ...b]);
        personStore.remember(m.map((x) => x.person));
        setNear(n);
        setParallel(p);
        setBacklinks(b);
        setPeople(m);
      })
      .catch((e) => onError(t('Kontext konnte nicht geladen werden: {e}', { e: String(e) })));
    return () => {
      alive = false;
    };
  }, [api, doc.id, doc.anchorAt, doc.kind, hours, refreshKey, onError]);

  // Namen im Text, die (noch) keine Erwähnung sind: aus dem gespeicherten Stand, nach jedem Speichern neu.
  useEffect(() => {
    if (!canLink || hiddenMap === null) {
      setUnlinked([]);
      return;
    }
    let alive = true;
    Promise.all([api.getDocument(doc.id), api.listPeople(), api.documentPeople(doc.id)])
      .then(([d, all, m]) => {
        if (!alive) return;
        const mentioned = new Set(m.map((x) => x.person.id));
        setUnlinked(findUnlinked(d.blocks, all, mentioned, new Set(hiddenMap[doc.id] ?? [])));
      })
      .catch(() => alive && setUnlinked([]));
    return () => {
      alive = false;
    };
  }, [api, doc.id, refreshKey, canLink, hiddenMap]);

  const link = async (u: UnlinkedMention) => {
    if (!onEditBlock) return;
    setLinking(u.person.id);
    try {
      personStore.remember([u.person]);
      const ok = await onEditBlock(u.blockId, (content) => linkFirst(content, u.pattern));
      if (!ok) onError(t('„{name}“ steht dort nicht mehr im Text.', { name: u.found }));
    } finally {
      setLinking(null);
    }
  };

  const hide = (u: UnlinkedMention) => {
    const others = (m: SharedSettings['unlinkedHidden'] | null) => (m?.[doc.id] ?? []).filter((id) => id !== u.person.id);
    setHiddenMap((m) => ({ ...m, [doc.id]: [...others(m), u.person.id] }));
    save(() => api.hideUnlinked(doc.id, u.person.id)).catch((e) => {
      setHiddenMap((m) => ({ ...m, [doc.id]: others(m) }));
      notSaved(e);
    });
  };

  // Termine aus Kalender-Abos im selben Zeitfenster (nur bei Notizen; ohne Abos bleibt der Abschnitt weg).
  useEffect(() => {
    if (hours === null || doc.kind === 'topic') {
      setEvents([]);
      return;
    }
    let alive = true;
    api.calendarEvents(doc.anchorAt - hours * HOUR, doc.anchorAt + hours * HOUR).then(
      (e) => alive && setEvents(e),
      () => alive && setEvents([]),
    );
    return () => {
      alive = false;
    };
  }, [api, doc.anchorAt, doc.kind, hours, calendarVersion, refreshKey]);

  const pickWindow = (h: number) => {
    setHours(h);
    setPreview(null);
    save(() => api.setContextWindow(h)).catch(notSaved);
  };

  const card = (m: DocumentMeta, meta: string, extra?: string, key = m.id, badges: string[] = []) => {
    const open = preview === key;
    return (
      <li key={key} className={extra ? 'wl-card wl-card--shared' : 'wl-card'}>
        <button
          type="button"
          className="wl-card__head"
          aria-expanded={open}
          title={onOpenSide ? t('Klick: Vorschau · Doppelklick: öffnen · Strg/⌘+Klick: daneben öffnen') : t('Klick: Vorschau · Doppelklick: öffnen')}
          onClick={(e) => {
            if (onOpenSide && (e.ctrlKey || e.metaKey)) onOpenSide(m.id);
            else setPreview(open ? null : key);
          }}
          onDoubleClick={() => onOpen(m.id)}
          onContextMenu={(e) =>
            menu.open(e, [
              { label: t('Öffnen'), run: () => onOpen(m.id) },
              ...(onOpenSide ? [{ label: t('Daneben öffnen'), run: () => onOpenSide(m.id) }] : []),
              ...(onOpenWindow ? [{ label: t('In neuem Fenster öffnen'), run: () => onOpenWindow(m.id) }] : []),
            ])
          }
        >
          <span className="wl-card__meta">{meta}</span>
          <span className="wl-card__title">{cardTitle(m)}</span>
          <TaskBadge meta={m} now={Date.now} />
          {badges.length > 0 && (
            <span className="wl-card__badges">
              {badges.map((b) => (
                <span key={b} className="wl-badge">
                  {b}
                </span>
              ))}
            </span>
          )}
          {extra && <span className="wl-card__shared">{extra}</span>}
        </button>
        {open && (
          <div className="wl-card__preview">
            <p>{m.snippet || t('Leer')}</p>
            <div className="wl-card__actions">
              <button type="button" className="wl-btn wl-btn--small" onClick={() => onOpen(m.id)}>
                {t('Öffnen')}
              </button>
              {onOpenSide && (
                <button type="button" className="wl-btn wl-btn--small" title={t('Neben dem aktuellen Dokument öffnen')} onClick={() => onOpenSide(m.id)}>
                  {t('Daneben öffnen')}
                </button>
              )}
            </div>
          </div>
        )}
      </li>
    );
  };

  // Jedes Dokument nur einmal: was schon weiter oben steht, bekommt dort einen Hinweis statt einer zweiten Karte.
  const nearIds = new Set(near.map((n) => n.id));
  const parallelIds = new Set(parallel.map((p) => p.id));
  const backlinkIds = new Set(backlinks.map((b) => b.id));
  const parallelRest = parallel.filter((p) => !nearIds.has(p.id));
  const backlinkRest = backlinks.filter((b) => !nearIds.has(b.id) && !parallelIds.has(b.id));

  const peopleSection = (
    <section>
      <h2 className="wl-sidebar__h">{t('Personen')}</h2>
      <ul className="wl-cards">
        {people.map((m) => {
          const hint = thenHint(m);
          return (
            <li key={m.person.id} className="wl-card">
              <button type="button" className="wl-card__head" title={t('Person öffnen')} onClick={() => onOpenPerson(m.person.id)}>
                <span className="wl-card__title">{m.person.displayName}</span>
                {personSubtitle(m.person) && <span className="wl-card__meta">{personSubtitle(m.person)}</span>}
                {hint && <span className="wl-card__shared">{hint}</span>}
              </button>
            </li>
          );
        })}
      </ul>
      {people.length === 0 && unlinked.length === 0 && <p className="wl-hint">{t('Niemand erwähnt. Mit @ eine Person erwähnen.')}</p>}
      {unlinked.length > 0 && (
        <>
          <h3 className="wl-sidebar__sub">{t('Im Text, aber nicht verknüpft')}</h3>
          <ul className="wl-cards wl-unlinked">
            {unlinked.map((u) => (
              <li key={u.person.id} className="wl-card wl-card--unlinked">
                <div className="wl-card__head wl-card__head--static">
                  <span className="wl-card__title">{u.person.displayName}</span>
                  <span className="wl-card__meta">
                    {[`„${u.found}“`, u.count > 1 ? t('{n}× im Text', { n: u.count }) : '', u.weak ? t('nur Vorname') : ''].filter(Boolean).join(' · ')}
                  </span>
                </div>
                <div className="wl-card__actions">
                  <button
                    type="button"
                    className="wl-btn wl-btn--small"
                    disabled={linking !== null}
                    title={t('Die erste Stelle im Text wird zur Erwähnung von {name}.', { name: u.person.displayName })}
                    onClick={() => void link(u)}
                  >
                    {t('Verknüpfen')}
                  </button>
                  <button
                    type="button"
                    className="wl-btn wl-btn--small wl-btn--quiet"
                    title={t('Für dieses Dokument nicht mehr vorschlagen')}
                    onClick={() => hide(u)}
                  >
                    {t('Ausblenden')}
                  </button>
                </div>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );

  const localGraph = (
    <LocalGraph api={api} docId={doc.id} refreshKey={refreshKey} onOpen={onOpen} onOpenPerson={onOpenPerson} onOpenGraph={onOpenGraph} onError={onError} />
  );

  if (doc.kind === 'topic') {
    const notes = backlinks.filter((b) => b.kind !== 'topic');
    const topics = backlinks.filter((b) => b.kind === 'topic');
    return (
      <aside className="wl-sidebar" aria-label={t('Kontext')}>
        {menu.element}
        {localGraph}
        <section>
          <h2 className="wl-sidebar__h">{t('Notizen zum Thema')}</h2>
          <ul className="wl-cards">{notes.map((b) => card(b, when(b), undefined, `bl-${b.id}`))}</ul>
          {notes.length === 0 && <p className="wl-hint">{t('Noch keine Notiz verweist hierher. In einer Notiz mit @ das Thema erwähnen.')}</p>}
        </section>
        {topics.length > 0 && (
          <section>
            <h2 className="wl-sidebar__h">{t('Verwandte Themen')}</h2>
            <ul className="wl-cards">{topics.map((b) => card(b, when(b), undefined, `tp-${b.id}`))}</ul>
          </section>
        )}
        {peopleSection}
      </aside>
    );
  }

  return (
    <aside className="wl-sidebar" aria-label={t('Kontext')}>
      {menu.element}
      {eventDialog && (
        <EventNoteDialog
          api={api}
          event={eventDialog}
          onClose={() => setEventDialog(null)}
          onError={onError}
          onCreated={(id) => {
            setEventDialog(null);
            onOpen(id);
          }}
        />
      )}
      {localGraph}
      <section>
        <div className="wl-sidebar__row">
          <h2 className="wl-sidebar__h">{t('Zeitlich nah')}</h2>
          <select
            className="wl-window-select"
            aria-label={t('Zeitfenster')}
            value={hours ?? DEFAULT_WINDOW_HOURS}
            onChange={(e) => pickWindow(Number(e.target.value))}
          >
            {WINDOWS.map((w) => (
              <option key={w.hours} value={w.hours}>
                {t(w.label)}
              </option>
            ))}
          </select>
        </div>
        <ul className="wl-cards">
          {near.map((n) =>
            card(
              n,
              `${when(n)} · ${formatDelta(n.deltaMs)}`,
              n.sharedTags.length || n.sharedPeople.length
                ? t('gemeinsam: {list}', { list: [...n.sharedPeople.map((x) => '@' + x), ...n.sharedTags.map((tag) => '#' + tag)].join(' ') })
                : undefined,
              `near-${n.id}`,
              [...(parallelIds.has(n.id) ? [t('parallel bearbeitet')] : []), ...(backlinkIds.has(n.id) ? [t('verlinkt hierher')] : [])],
            ),
          )}
        </ul>
        {near.length === 0 && <p className="wl-hint">{t('Nichts in diesem Zeitfenster.')}</p>}
      </section>
      {events.length > 0 && (
        <section>
          <h2 className="wl-sidebar__h">{t('Termine')}</h2>
          <ul className="wl-cards">
            {events.map((e) => {
              const own = e.noteId === doc.id;
              return (
                <li key={eventKey(e)} className={own ? 'wl-card' : 'wl-card wl-card--unlinked'}>
                  <div className="wl-card__head wl-card__head--static">
                    <span className="wl-card__meta">
                      {[`${formatDay(e.startAt)} · ${eventTime(e)}`, own ? t('Termin dieser Notiz') : ''].filter(Boolean).join(' · ')}
                    </span>
                    <span className="wl-card__title">{e.summary.trim() || t('Termin ohne Titel')}</span>
                    {e.location.trim() && <span className="wl-card__meta">{e.location.trim()}</span>}
                  </div>
                  {!own && (
                    <div className="wl-card__actions">
                      {e.noteId ? (
                        <button type="button" className="wl-btn wl-btn--small" onClick={() => onOpen(e.noteId!)}>
                          {t('Notiz öffnen')}
                        </button>
                      ) : (
                        <button type="button" className="wl-btn wl-btn--small" onClick={() => setEventDialog(e)}>
                          {t('Notiz anlegen')}
                        </button>
                      )}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <section>
        <h2 className="wl-sidebar__h">{t('Parallel bearbeitet')}</h2>
        <ul className="wl-cards">
          {parallelRest.map((p) =>
            card(
              p,
              `${t('bearbeitet {time}', { time: `${formatTime(p.from)}${p.to - p.from >= 60_000 ? `–${formatTime(p.to)}` : ''}` })} · ${formatDay(p.from)}`,
              undefined,
              `par-${p.id}`,
              backlinkIds.has(p.id) ? [t('verlinkt hierher')] : [],
            ),
          )}
        </ul>
        {parallelRest.length === 0 && (
          <p className="wl-hint">{parallel.length ? t('Steht schon unter „Zeitlich nah“.') : t('Nichts gleichzeitig bearbeitet.')}</p>
        )}
      </section>
      <section>
        <h2 className="wl-sidebar__h">{t('Backlinks')}</h2>
        <ul className="wl-cards">{backlinkRest.map((b) => card(b, when(b), undefined, `bl-${b.id}`))}</ul>
        {backlinkRest.length === 0 && <p className="wl-hint">{backlinks.length ? t('Steht schon weiter oben.') : t('Noch keine Backlinks.')}</p>}
      </section>
      {peopleSection}
    </aside>
  );
}
