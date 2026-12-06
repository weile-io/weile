import { useEffect, useState } from 'react';
import type { ContextApi, DocumentMeta } from '../api/types';
import { TimeAxis } from '../components/TimeAxis';
import { docLinkStore, documentLabel } from '../editor/docLinkStore';
import { formatTime } from '../lib/time';
import { buildTimelineRows } from '../lib/timeline';

interface Props {
  api: ContextApi;
  now: () => number;
  onOpen: (id: string) => void;
  onCreate: (anchorAt?: number) => void;
  onError: (message: string) => void;
}

/** Startansicht: Liste nach Tagen mit maßstabsgetreuer Zeitachse am Rand. */
export function TimelineView({ api, now, onOpen, onCreate, onError }: Props) {
  const [docs, setDocs] = useState<DocumentMeta[] | null>(null);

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
  }, [api, onError]);

  if (docs === null) return <main className="ctx-timeline" aria-busy="true" />;

  const t = now();
  const rows = buildTimelineRows(docs, t);

  return (
    <main className="ctx-timeline">
      {docs.length === 0 ? (
        <div className="ctx-empty">
          <p>Noch keine Dokumente.</p>
          <button type="button" className="ctx-btn ctx-btn--primary" onClick={() => onCreate()}>
            Erstes Dokument anlegen
          </button>
          <p className="ctx-hint">oder Strg/⌘ + N</p>
        </div>
      ) : (
        <div className="ctx-timeline__body">
          <TimeAxis docs={docs} now={t} onPick={(ms) => onCreate(ms)} />
          <ol className="ctx-timeline__list">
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
                <li key={r.key}>
                  <button type="button" className="ctx-entry" onClick={() => onOpen(r.doc.id)}>
                    <span className="ctx-entry__time">{formatTime(r.doc.anchorAt)}</span>
                    <span className="ctx-entry__main">
                      <span className="ctx-entry__title">{documentLabel(r.doc)}</span>
                      <span className="ctx-entry__snippet">{r.doc.snippet || 'Leer'}</span>
                    </span>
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
        </div>
      )}
    </main>
  );
}
