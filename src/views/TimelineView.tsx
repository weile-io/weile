import { useEffect, useMemo, useRef, useState } from 'react';
import type { ContextApi, DocumentMeta, SearchHit } from '../api/types';
import { Excerpt } from '../components/Excerpt';
import { TimeAxis } from '../components/TimeAxis';
import { docLinkStore } from '../editor/docLinkStore';
import { isTyping, keyLabel } from '../lib/keys';
import { formatTime } from '../lib/time';
import { buildTimelineRows, snippetWithoutTags, visibleSpan } from '../lib/timeline';

export const SEARCH_DELAY_MS = 200;

interface Props {
  api: ContextApi;
  now: () => number;
  onOpen: (id: string) => void;
  onCreate: (anchorAt?: number) => void;
  onError: (message: string) => void;
}

/** Startansicht: Liste nach Tagen mit maßstabsgetreuer Zeitachse am Rand, darüber die Suche. */
export function TimelineView({ api, now, onOpen, onCreate, onError }: Props) {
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
      .catch((e) => onError(`Timeline konnte nicht geladen werden: ${String(e)}`));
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
        (e) => onError(`Suche fehlgeschlagen: ${String(e)}`),
      );
    }, SEARCH_DELAY_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, query, onError, version]);

  const hitIds = useMemo(() => (hits ? new Set(hits.map((h) => h.id)) : null), [hits]);

  // Welche Einträge gerade zu sehen sind – als Band auf der Zeitachse.
  const listRef = useRef<HTMLOListElement>(null);
  const [visible, setVisible] = useState<{ newest: number; oldest: number } | null>(null);
  useEffect(() => {
    let frame = 0;
    const measure = () => {
      frame = 0;
      const items = [...(listRef.current?.querySelectorAll<HTMLElement>('[data-anchor]') ?? [])];
      const top = document.querySelector('.ctx-topbar')?.getBoundingClientRect().bottom ?? 0;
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

  if (docs === null) return <main className="ctx-timeline" aria-busy="true" />;

  const t = now();
  const excerpts = new Map(hits?.map((h) => [h.id, h.excerpt]));
  const rows = buildTimelineRows(hits ?? docs, t);

  return (
    <main className="ctx-timeline">
      {docs.length === 0 ? (
        <div className="ctx-empty">
          <p>Noch keine Dokumente.</p>
          <button type="button" className="ctx-btn ctx-btn--primary" onClick={() => onCreate()}>
            Erstes Dokument anlegen
          </button>
          <p className="ctx-hint">oder {keyLabel('Mod+N')}</p>
        </div>
      ) : (
        <>
          <div className="ctx-search">
            <input
              ref={searchRef}
              type="search"
              className="ctx-search__input"
              aria-label="Suchen"
              placeholder="Suchen … (Wörter, #tag)  –  Taste /"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Escape' && query) {
                  e.stopPropagation();
                  setQuery('');
                }
              }}
            />
            <span className="ctx-search__status" role="status">
              {hits && (hits.length === 1 ? '1 Treffer' : `${hits.length} Treffer`)}
            </span>
          </div>
          <div className="ctx-timeline__body">
            <TimeAxis docs={docs} now={t} onPick={(ms) => onCreate(ms)} highlight={hitIds} visible={visible} />
            {hits && hits.length === 0 ? (
              <p className="ctx-hint ctx-timeline__list">Keine Treffer für „{query.trim()}“.</p>
            ) : (
              <ol ref={listRef} className="ctx-timeline__list">
                {rows.map((r) =>
                  r.kind === 'day' ? (
                    <li key={r.key} className="ctx-day">
                      {r.label}
                    </li>
                  ) : r.kind === 'gap' ? (
                    <li key={r.key} className="ctx-gap">
                      <span>{r.label}</span>
                    </li>
                  ) : (
                    <li key={r.key} data-anchor={r.doc.anchorAt}>
                      <button type="button" className="ctx-entry" onClick={() => onOpen(r.doc.id)}>
                        <span className="ctx-entry__time">{formatTime(r.doc.anchorAt)}</span>
                        <EntryText doc={r.doc} excerpt={excerpts.get(r.doc.id)} />
                        <span className="ctx-entry__tags">
                          {r.doc.tags.map((tag) => (
                            <span key={tag} className="ctx-tag">
                              #{tag}
                            </span>
                          ))}
                        </span>
                      </button>
                    </li>
                  ),
                )}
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
      <span className="ctx-entry__main">
        <span className={text ? 'ctx-entry__lead' : 'ctx-entry__lead ctx-entry__lead--empty'}>{text ?? 'Leer'}</span>
      </span>
    );
  }
  return (
    <span className="ctx-entry__main">
      <span className="ctx-entry__title">{doc.title.trim()}</span>
      {text && <span className="ctx-entry__snippet">{text}</span>}
    </span>
  );
}
