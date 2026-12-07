import { useEffect, useState } from 'react';
import type { ContextApi, DocumentMeta, NearDocument, ParallelDocument } from '../api/types';
import { docLinkStore, documentLabel } from '../editor/docLinkStore';
import { formatDay, formatDelta, formatTime, HOUR } from '../lib/time';
import { TaskBadge } from './TaskBadge';

export const WINDOW_SETTING = 'contextWindowHours';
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
  api: ContextApi;
  doc: Pick<DocumentMeta, 'id' | 'anchorAt'>;
  /** Ändert sich nach Speichern/Umdatieren, damit die Abschnitte neu geladen werden. */
  refreshKey: number;
  onOpen: (id: string) => void;
  /** Dokument neben dem aktuellen öffnen (F3); ohne → kein Knopf. */
  onOpenSide?: (id: string) => void;
  onError: (message: string) => void;
}

/** Ohne Titel steht die Zeit schon in der Meta-Zeile – dann lieber den Textanfang zeigen. */
export const cardTitle = (m: DocumentMeta) =>
  m.title.trim() || (m.snippet ? (m.snippet.length > 60 ? m.snippet.slice(0, 60) + '…' : m.snippet) : documentLabel(m));

const when = (m: DocumentMeta) => `${formatDay(m.anchorAt)} · ${formatTime(m.anchorAt)}`;

/** Seitenleiste im Dokument: zeitlich nah, parallel bearbeitet, Backlinks. */
export function ContextSidebar({ api, doc, refreshKey, onOpen, onOpenSide, onError }: Props) {
  const [hours, setHours] = useState<number | null>(null);
  const [near, setNear] = useState<NearDocument[]>([]);
  const [parallel, setParallel] = useState<ParallelDocument[]>([]);
  const [backlinks, setBacklinks] = useState<DocumentMeta[]>([]);
  const [preview, setPreview] = useState<string | null>(null);

  useEffect(() => {
    api.getSetting<number>(WINDOW_SETTING).then(
      (h) => setHours(WINDOWS.some((w) => w.hours === h) ? (h as number) : DEFAULT_WINDOW_HOURS),
      () => setHours(DEFAULT_WINDOW_HOURS),
    );
  }, [api]);

  useEffect(() => {
    if (hours === null) return;
    let alive = true;
    Promise.all([api.near(doc.id, hours * HOUR), api.parallel(doc.id), api.backlinks(doc.id)])
      .then(([n, p, b]) => {
        if (!alive) return;
        docLinkStore.remember([...n, ...p, ...b]);
        setNear(n);
        setParallel(p);
        setBacklinks(b);
      })
      .catch((e) => onError(`Kontext konnte nicht geladen werden: ${String(e)}`));
    return () => {
      alive = false;
    };
  }, [api, doc.id, doc.anchorAt, hours, refreshKey, onError]);

  const pickWindow = (h: number) => {
    setHours(h);
    setPreview(null);
    api.setSetting(WINDOW_SETTING, h).catch(() => {});
  };

  const card = (m: DocumentMeta, meta: string, extra?: string, key = m.id) => {
    const open = preview === key;
    return (
      <li key={key} className={extra ? 'ctx-card ctx-card--shared' : 'ctx-card'}>
        <button
          type="button"
          className="ctx-card__head"
          aria-expanded={open}
          title={onOpenSide ? 'Klick: Vorschau · Doppelklick: öffnen · Strg/⌘+Klick: daneben öffnen' : 'Klick: Vorschau · Doppelklick: öffnen'}
          onClick={(e) => {
            if (onOpenSide && (e.ctrlKey || e.metaKey)) onOpenSide(m.id);
            else setPreview(open ? null : key);
          }}
          onDoubleClick={() => onOpen(m.id)}
        >
          <span className="ctx-card__meta">{meta}</span>
          <span className="ctx-card__title">{cardTitle(m)}</span>
          <TaskBadge meta={m} now={Date.now()} />
          {extra && <span className="ctx-card__shared">{extra}</span>}
        </button>
        {open && (
          <div className="ctx-card__preview">
            <p>{m.snippet || 'Leer'}</p>
            <div className="ctx-card__actions">
              <button type="button" className="ctx-btn ctx-btn--small" onClick={() => onOpen(m.id)}>
                Öffnen
              </button>
              {onOpenSide && (
                <button type="button" className="ctx-btn ctx-btn--small" title="Neben dem aktuellen Dokument öffnen" onClick={() => onOpenSide(m.id)}>
                  Daneben öffnen
                </button>
              )}
            </div>
          </div>
        )}
      </li>
    );
  };

  return (
    <aside className="ctx-sidebar" aria-label="Kontext">
      <section>
        <h2 className="ctx-sidebar__h">Zeitlich nah</h2>
        <div role="group" aria-label="Zeitfenster" className="ctx-windows">
          {WINDOWS.map((w) => (
            <button
              key={w.hours}
              type="button"
              className="ctx-window"
              aria-pressed={w.hours === hours}
              onClick={() => pickWindow(w.hours)}
            >
              {w.label}
            </button>
          ))}
        </div>
        <ul className="ctx-cards">
          {near.map((n) =>
            card(
              n,
              `${when(n)} · ${formatDelta(n.deltaMs)}`,
              n.sharedTags.length ? `gemeinsam: ${n.sharedTags.map((t) => '#' + t).join(' ')}` : undefined,
              `near-${n.id}`,
            ),
          )}
        </ul>
        {near.length === 0 && <p className="ctx-hint">Nichts in diesem Zeitfenster.</p>}
      </section>
      <section>
        <h2 className="ctx-sidebar__h">Parallel bearbeitet</h2>
        <ul className="ctx-cards">
          {parallel.map((p) =>
            card(p, `bearbeitet ${formatTime(p.from)}${p.to - p.from >= 60_000 ? `–${formatTime(p.to)}` : ''} · ${formatDay(p.from)}`, undefined, `par-${p.id}`),
          )}
        </ul>
        {parallel.length === 0 && <p className="ctx-hint">Nichts gleichzeitig bearbeitet.</p>}
      </section>
      <section>
        <h2 className="ctx-sidebar__h">Backlinks</h2>
        <ul className="ctx-cards">{backlinks.map((b) => card(b, when(b), undefined, `bl-${b.id}`))}</ul>
        {backlinks.length === 0 && <p className="ctx-hint">Noch keine Backlinks.</p>}
      </section>
    </aside>
  );
}
