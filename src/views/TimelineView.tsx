import { t, tn } from '../i18n';
import { useEffect, useMemo, useRef, useState } from 'react';
import type { WeileApi, DocumentMeta, SearchHit } from '../api/types';
import { useContextMenu } from '../components/ContextMenu';
import { Excerpt } from '../components/Excerpt';
import { TaskBadge } from '../components/TaskBadge';
import { TimeAxis } from '../components/TimeAxis';
import { docLinkStore } from '../editor/docLinkStore';
import { isTyping, keyLabel } from '../lib/keys';
import { formatDay, formatTime, startOfDay } from '../lib/time';
import { buildTimelineRows, rowForDay, snippetWithoutTags, visibleSpan } from '../lib/timeline';

export const SEARCH_DELAY_MS = 200;
const GOTO_NOTICE = 'goto-notice';

interface Props {
  api: WeileApi;
  now: () => number;
  onOpen: (id: string) => void;
  onCreate: (anchorAt?: number) => void;
  /** Rechtsklick auf einen Eintrag: in eigenem Fenster öffnen (nur Desktop). */
  onOpenWindow?: (id: string) => void;
  onError: (message: string) => void;
  /** Zeitpunkt, zu dessen Tag beim Öffnen gesprungen wird („Gehe zu …“ in der Befehlspalette). */
  goTo?: number;
}

/** Startansicht: Liste nach Tagen mit maßstabsgetreuer Zeitachse am Rand, darüber die Suche. */
export function TimelineView({ api, now, onOpen, onCreate, onError, goTo, onOpenWindow }: Props) {
  const menu = useContextMenu();
  const [docs, setDocs] = useState<DocumentMeta[] | null>(null);
  const [query, setQuery] = useState('');
  const [hits, setHits] = useState<SearchHit[] | null>(null); // null = keine Suche aktiv
  const searchRef = useRef<HTMLInputElement>(null);
  // Steigt, wenn ein KI-Agent ein Dokument angelegt hat: Liste und Suche neu laden, ohne die
  // Ansicht neu aufzubauen (Suchbegriff und Scrollposition bleiben).
  const [version, setVersion] = useState(0);
  useEffect(() => api.onDocumentsChanged(() => setVersion((v) => v + 1)), [api]);

  // „/“ springt ins Suchfeld (wenn nicht gerade getippt wird).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !isTyping(e.target) && searchRef.current) {
        e.preventDefault();
        searchRef.current.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  useEffect(() => {
    let alive = true;
    api
      .listDocuments()
      .then((d) => {
        if (!alive) return;
        docLinkStore.remember(d);
        setDocs(d);
      })
      .catch((e) => onError(t('Timeline konnte nicht geladen werden: {e}', { e: String(e) })));
    return () => {
      alive = false;
    };
  }, [api, onError, version]);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits(null);
      return;
    }
    let alive = true;
    const timer = setTimeout(() => {
      api.search(q).then(
        (h) => alive && setHits(h),
        (e) => onError(t('Suche fehlgeschlagen: {e}', { e: String(e) })),
      );
    }, SEARCH_DELAY_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, query, onError, version]);

  // „Gehe zu <Tag>“: einmal nach dem Laden zur passenden Zeile springen. Gibt es an dem Tag nichts,
  // steht an der Stelle ein Hinweis (mit „Dokument anlegen“), und der bekommt den Fokus.
  const [jump, setJump] = useState<{ key: string; exact: boolean; after: boolean } | null>(null);
  const listRef = useRef<HTMLOListElement>(null);
  useEffect(() => {
    if (goTo === undefined || docs === null || jump) return;
    const rows = buildTimelineRows(docs, now());
    const target = rowForDay(rows, goTo);
    if (!target) return;
    const row = rows.find((r) => r.key === target.key);
    // Älter als alle Einträge: Hinweis ans Ende, sonst vor die Zielzeile.
    setJump({ ...target, after: row?.kind === 'day' && row.day > startOfDay(goTo) });
  }, [goTo, docs, now, jump]);
  useEffect(() => {
    if (!jump) return;
    const el = listRef.current?.querySelector<HTMLElement>(`[data-row="${jump.exact ? jump.key : GOTO_NOTICE}"]`);
    el?.scrollIntoView?.({ block: 'start' });
    el?.focus({ preventScroll: true });
  }, [jump]);

  const hitIds = useMemo(() => (hits ? new Set(hits.map((h) => h.id)) : null), [hits]);

  // Welche Einträge gerade zu sehen sind – als Band auf der Zeitachse.
  const [visible, setVisible] = useState<{ newest: number; oldest: number } | null>(null);
  useEffect(() => {
    let frame = 0;
    const measure = () => {
      frame = 0;
      const items = [...(listRef.current?.querySelectorAll<HTMLElement>('[data-anchor]') ?? [])];
      const top = document.querySelector('.wl-topbar')?.getBoundingClientRect().bottom ?? 0;
      const span = visibleSpan(
        items.map((el) => {
          const r = el.getBoundingClientRect();
          return { anchorAt: Number(el.dataset.anchor), top: r.top, bottom: r.bottom };
        }),
        top,
        window.innerHeight,
      );
      setVisible((v) => (v?.newest === span?.newest && v?.oldest === span?.oldest ? v : span));
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(measure);
    };
    measure();
    document.addEventListener('scroll', schedule, { capture: true, passive: true });
    window.addEventListener('resize', schedule);
    return () => {
      if (frame) cancelAnimationFrame(frame);
      document.removeEventListener('scroll', schedule, { capture: true });
      window.removeEventListener('resize', schedule);
    };
  }, [docs, hits]);

  if (docs === null) return <main className="wl-timeline" aria-busy="true" />;

  const nowMs = now();
  const excerpts = new Map(hits?.map((h) => [h.id, h.excerpt]));
  // Themen haben keinen Zeitpunkt: als Treffer über der Zeitleiste statt an ihrem Anlagetag.
  const topicHits = hits?.filter((h) => h.kind === 'topic') ?? [];
  const rows = buildTimelineRows(hits ? hits.filter((h) => h.kind !== 'topic') : docs, nowMs);
  const notice =
    goTo !== undefined && jump && !jump.exact && !hits ? (
      <li key={GOTO_NOTICE} className="wl-notice wl-timeline__goto" data-row={GOTO_NOTICE} tabIndex={-1} role="status">
        <span>{t('Am {day} gibt es keine Einträge. Hier läge er.', { day: formatDay(goTo) })}</span>
        <button type="button" className="wl-btn" onClick={() => onCreate(goTo)}>
          {t('Dokument für diesen Tag anlegen')}
        </button>
      </li>
    ) : null;

  return (
    <main className="wl-timeline">
      {menu.element}
      {docs.length === 0 ? (
        <div className="wl-empty">
          <p>{t('Noch keine Dokumente.')}</p>
          <button type="button" className="wl-btn wl-btn--primary" onClick={() => onCreate()}>
            {t('Erstes Dokument anlegen')}
          </button>
          <p className="wl-hint">{t('oder {key}', { key: keyLabel('Mod+N') })}</p>
        </div>
      ) : (
        <>
          <div className="wl-search">
            <input
              ref={searchRef}
              type="search"
              className="wl-search__input"
              aria-label={t('Suchen')}
              placeholder={t('Suchen … (Wörter, #tag)  –  Taste /')}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape' && query) {
                  e.stopPropagation();
                  setQuery('');
                }
              }}
            />
            <span className="wl-search__status" role="status">
              {hits && tn(hits.length, '1 Treffer', '{n} Treffer')}
            </span>
          </div>
          <div className="wl-timeline__body">
            <TimeAxis docs={docs} now={nowMs} onPick={(ms) => onCreate(ms)} highlight={hitIds} visible={visible} />
            {hits && hits.length === 0 ? (
              <p className="wl-hint wl-timeline__list">{t('Keine Treffer für „{query}“.', { query: query.trim() })}</p>
            ) : (
              <ol className="wl-timeline__list" ref={listRef}>
                {topicHits.length > 0 && (
                  <li key="topics" className="wl-day">
                    {t('Themen')}
                  </li>
                )}
                {topicHits.map((h) => (
                  <li key={`topic-${h.id}`}>
                    <button type="button" className="wl-entry" onClick={() => onOpen(h.id)}>
                      <span className="wl-entry__time">{t('Thema')}</span>
                      <EntryText doc={h} excerpt={h.excerpt} />
                      <span className="wl-entry__tags">
                        <TaskBadge meta={h} now={now} />
                      </span>
                    </button>
                  </li>
                ))}
                {rows.flatMap((r) => [
                  ...(notice && !jump!.after && r.key === jump!.key ? [notice] : []),
                  r.kind === 'day' ? (
                    <li
                      key={r.key}
                      className={jump?.exact && jump.key === r.key ? 'wl-day wl-day--target' : 'wl-day'}
                      data-row={r.key}
                      tabIndex={-1}
                    >
                      {r.label}
                    </li>
                  ) : r.kind === 'gap' ? (
                    <li key={r.key} className="wl-gap">
                      <span>{r.label}</span>
                    </li>
                  ) : (
                    <li key={r.key} data-anchor={r.doc.anchorAt}>
                      <button
                        type="button"
                        className="wl-entry"
                        onClick={() => onOpen(r.doc.id)}
                        onContextMenu={(e) =>
                          onOpenWindow &&
                          menu.open(e, [
                            { label: t('Öffnen'), run: () => onOpen(r.doc.id) },
                            { label: t('In neuem Fenster öffnen'), run: () => onOpenWindow(r.doc.id) },
                          ])
                        }
                      >
                        <span className="wl-entry__time">{formatTime(r.doc.anchorAt)}</span>
                        <EntryText doc={r.doc} excerpt={excerpts.get(r.doc.id)} />
                        <span className="wl-entry__tags">
                          <TaskBadge meta={r.doc} now={now} />
                          {r.doc.tags.map((tag) => (
                            <span key={tag} className="wl-tag">
                              #{tag}
                            </span>
                          ))}
                        </span>
                      </button>
                    </li>
                  ),
                ])}
                {notice && jump!.after && notice}
              </ol>
            )}
          </div>
        </>
      )}
    </main>
  );
}

/**
 * Titel und Textanfang eines Eintrags. Ohne Titel steht der Textanfang an seiner Stelle (zweizeilig),
 * statt Datum und Uhrzeit zu wiederholen, die links und in der Tagesüberschrift schon stehen.
 * Außerhalb der Suche fehlen die Tags im Text, weil sie als Chips daneben stehen.
 */
function EntryText({ doc, excerpt }: { doc: DocumentMeta; excerpt?: string }) {
  const text = excerpt !== undefined ? <Excerpt text={excerpt} /> : snippetWithoutTags(doc.snippet, doc.tags) || null;
  if (!doc.title.trim()) {
    return (
      <span className="wl-entry__main">
        <span className={text ? 'wl-entry__lead' : 'wl-entry__lead wl-entry__lead--empty'}>{text ?? t('Leer')}</span>
      </span>
    );
  }
  return (
    <span className="wl-entry__main">
      <span className="wl-entry__title">{doc.title.trim()}</span>
      {text && <span className="wl-entry__snippet">{text}</span>}
    </span>
  );
}
