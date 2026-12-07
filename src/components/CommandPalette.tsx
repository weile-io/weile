import { useEffect, useMemo, useRef, useState } from 'react';
import type { ContextApi, DocumentMeta, SearchHit } from '../api/types';
import { documentLabel } from '../editor/docLinkStore';
import { keyLabel } from '../lib/keys';
import { formatDay, formatTime, parseGermanDay } from '../lib/time';
import { Excerpt } from './Excerpt';

export const PALETTE_SEARCH_DELAY_MS = 150;
const RECENT = 8;

export interface Command {
  id: string;
  label: string;
  /** Tastenkürzel o. Ä., nur zur Anzeige. */
  hint?: string;
  run?: () => void;
  /** Statt auszuführen: diesen Text ins Eingabefeld setzen, Palette bleibt offen (z. B. „gehe zu “). */
  fill?: string;
}

/** „gehe zu 3.11.“, „zu gestern“, „springe zu Mo“ → der Datumsteil; sonst die ganze Eingabe. */
export function dateQuery(q: string): string {
  return q.trim().replace(/^(?:(?:gehe?|springe?)\s+)?(?:zu|zum|nach)\s+/i, '');
}

/** Langes Datum für den Sprungbefehl: „Montag, 3. November 2025“. */
const longDay = (ms: number) => new Date(ms).toLocaleDateString('de-DE', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });

interface Props {
  api: ContextApi;
  commands: Command[];
  onOpenDocument: (id: string) => void;
  /** Mod+Enter / Mod+Klick: neben dem aktuellen Dokument öffnen; ohne → wie Enter. */
  onOpenDocumentSide?: (id: string) => void;
  onClose: () => void;
  onError: (message: string) => void;
  /** Ist die Eingabe ein Tag („gestern“, „3.11.“, „gehe zu Mo“), wird „Gehe zu …“ angeboten. */
  onGoTo?: (at: number) => void;
  now?: () => number;
}

type Item =
  | { kind: 'command'; key: string; command: Command }
  | { kind: 'doc'; key: string; doc: DocumentMeta; excerpt?: string };

/** Strg+K bzw. ⌘K: Befehle und Dokumente (zuletzt bearbeitet bzw. Suchtreffer) per Tastatur. */
export function CommandPalette({ api, commands, onOpenDocument, onOpenDocumentSide, onClose, onError, onGoTo, now = Date.now }: Props) {
  const [query, setQuery] = useState('');
  const [recent, setRecent] = useState<DocumentMeta[]>([]);
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    api.listDocuments().then(
      (d) => setRecent([...d].sort((a, b) => b.updatedAt - a.updatedAt).slice(0, RECENT)),
      (e) => onError(`Dokumente konnten nicht geladen werden: ${String(e)}`),
    );
  }, [api, onError]);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setHits([]);
      return;
    }
    let alive = true;
    const timer = setTimeout(() => {
      api.search(q).then(
        (h) => alive && setHits(h),
        (e) => onError(`Suche fehlgeschlagen: ${String(e)}`),
      );
    }, PALETTE_SEARCH_DELAY_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, query, onError]);

  const items = useMemo<Item[]>(() => {
    const q = query.trim().toLowerCase();
    const at = onGoTo && q ? parseGermanDay(dateQuery(q), now()) : null;
    const jump: Item[] =
      at === null ? [] : [{ kind: 'command', key: 'cmd-goto-day', command: { id: 'goto-day', label: `Gehe zu ${longDay(at)}`, run: () => onGoTo!(at) } }];
    const cmds = commands
      // Ist schon ein Tag erkannt, sind die festen „Gehe zu …“-Befehle überflüssig.
      .filter((c) => (!q || c.label.toLowerCase().includes(q)) && !(jump.length && c.id.startsWith('goto')))
      .map((c): Item => ({ kind: 'command', key: `cmd-${c.id}`, command: c }));
    const docs = q
      ? hits.map((h): Item => ({ kind: 'doc', key: `doc-${h.id}`, doc: h, excerpt: h.excerpt }))
      : recent.map((d): Item => ({ kind: 'doc', key: `doc-${d.id}`, doc: d }));
    return [...jump, ...cmds, ...docs];
  }, [commands, hits, recent, query, onGoTo, now]);

  useEffect(() => setActive(0), [query]);
  const current = Math.min(active, Math.max(0, items.length - 1));

  useEffect(() => {
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [current]);

  const run = (item: Item, beside = false) => {
    if (item.kind === 'command' && item.command.fill !== undefined) {
      setQuery(item.command.fill);
      inputRef.current?.focus();
      return;
    }
    onClose();
    if (item.kind === 'command') item.command.run?.();
    else if (beside && onOpenDocumentSide) onOpenDocumentSide(item.doc.id);
    else onOpenDocument(item.doc.id);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (items.length) setActive((current + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (items[current]) run(items[current], e.ctrlKey || e.metaKey);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  };

  const firstDoc = items.findIndex((i) => i.kind === 'doc');
  const docHeading = query.trim() ? 'Dokumente' : 'Zuletzt bearbeitet';

  return (
    <div className="ctx-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="ctx-palette" role="dialog" aria-modal="true" aria-label="Befehlspalette">
        <input
          ref={inputRef}
          autoFocus
          className="ctx-palette__input"
          role="combobox"
          aria-expanded="true"
          aria-controls="ctx-palette-list"
          aria-activedescendant={items[current] ? `ctx-opt-${items[current].key}` : undefined}
          aria-label="Suchen oder Befehl"
          placeholder="Suchen oder Befehl …"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onKeyDown}
        />
        <ul id="ctx-palette-list" ref={listRef} className="ctx-palette__list" role="listbox" aria-label="Ergebnisse">
          {items.map((item, i) => (
            <li
              key={item.key}
              id={`ctx-opt-${item.key}`}
              role="option"
              aria-selected={i === current}
              className="ctx-palette__item"
              data-heading={i === firstDoc ? docHeading : i === 0 && item.kind === 'command' ? 'Befehle' : undefined}
              onMouseMove={() => i !== current && setActive(i)}
              onClick={(e) => run(item, e.ctrlKey || e.metaKey)}
            >
              {item.kind === 'command' ? (
                <>
                  <span className="ctx-palette__label">{item.command.label}</span>
                  {item.command.hint && <kbd className="ctx-palette__hint">{item.command.hint}</kbd>}
                </>
              ) : (
                <>
                  <span className="ctx-palette__label">
                    {documentLabel(item.doc)}
                    {item.excerpt && (
                      <span className="ctx-palette__excerpt">
                        <Excerpt text={item.excerpt} />
                      </span>
                    )}
                  </span>
                  <span className="ctx-palette__hint">
                    {formatDay(item.doc.anchorAt)} · {formatTime(item.doc.anchorAt)}
                  </span>
                </>
              )}
            </li>
          ))}
        </ul>
        {items.length === 0 && <p className="ctx-hint ctx-palette__empty">Nichts gefunden.</p>}
        {onOpenDocumentSide && firstDoc >= 0 && (
          <p className="ctx-palette__foot">
            <kbd>{keyLabel('Mod+Enter')}</kbd> öffnet ein Dokument neben dem aktuellen
          </p>
        )}
      </div>
    </div>
  );
}
