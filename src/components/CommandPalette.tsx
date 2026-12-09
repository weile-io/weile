import { useEffect, useMemo, useRef, useState } from 'react';
import type { ContextApi, DocumentMeta, Person, SearchHit } from '../api/types';
import { documentLabel } from '../editor/docLinkStore';
import { personSubtitle } from '../lib/people';
import { formatDay, formatTime } from '../lib/time';
import { Excerpt } from './Excerpt';

export const PALETTE_SEARCH_DELAY_MS = 150;
const RECENT = 8;

export interface Command {
  id: string;
  label: string;
  /** Tastenkürzel o. Ä., nur zur Anzeige. */
  hint?: string;
  run: () => void;
}

interface Props {
  api: ContextApi;
  commands: Command[];
  onOpenDocument: (id: string) => void;
  onOpenPerson: (id: string) => void;
  onClose: () => void;
  onError: (message: string) => void;
}

type Item =
  | { kind: 'command'; key: string; command: Command }
  | { kind: 'doc'; key: string; doc: DocumentMeta; excerpt?: string }
  | { kind: 'person'; key: string; person: Person };

const PEOPLE = 5;

/** Strg+K bzw. ⌘K: Befehle, Personen und Dokumente (zuletzt bearbeitet bzw. Suchtreffer) per Tastatur. */
export function CommandPalette({ api, commands, onOpenDocument, onOpenPerson, onClose, onError }: Props) {
  const [query, setQuery] = useState('');
  const [recent, setRecent] = useState<DocumentMeta[]>([]);
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [people, setPeople] = useState<Person[]>([]);
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);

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
      setPeople([]);
      return;
    }
    let alive = true;
    const timer = setTimeout(() => {
      Promise.all([api.search(q), api.listPeople(q)]).then(
        ([h, p]) => {
          if (!alive) return;
          setHits(h);
          setPeople(p.slice(0, PEOPLE));
        },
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
    const cmds = commands
      .filter((c) => !q || c.label.toLowerCase().includes(q))
      .map((c): Item => ({ kind: 'command', key: `cmd-${c.id}`, command: c }));
    const persons = q ? people.map((p): Item => ({ kind: 'person', key: `person-${p.id}`, person: p })) : [];
    const docs = q
      ? hits.map((h): Item => ({ kind: 'doc', key: `doc-${h.id}`, doc: h, excerpt: h.excerpt }))
      : recent.map((d): Item => ({ kind: 'doc', key: `doc-${d.id}`, doc: d }));
    return [...cmds, ...persons, ...docs];
  }, [commands, hits, people, recent, query]);

  useEffect(() => setActive(0), [query]);
  const current = Math.min(active, Math.max(0, items.length - 1));

  useEffect(() => {
    listRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [current]);

  const run = (item: Item) => {
    onClose();
    if (item.kind === 'command') item.command.run();
    else if (item.kind === 'person') onOpenPerson(item.person.id);
    else onOpenDocument(item.doc.id);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      if (items.length) setActive((current + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      if (items[current]) run(items[current]);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  };

  const firstDoc = items.findIndex((i) => i.kind === 'doc');
  const firstPerson = items.findIndex((i) => i.kind === 'person');
  const docHeading = query.trim() ? 'Dokumente' : 'Zuletzt bearbeitet';
  const heading = (i: number, item: Item) =>
    i === firstDoc ? docHeading : i === firstPerson ? 'Personen' : i === 0 && item.kind === 'command' ? 'Befehle' : undefined;

  return (
    <div className="ctx-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="ctx-palette" role="dialog" aria-modal="true" aria-label="Befehlspalette">
        <input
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
              data-heading={heading(i, item)}
              onMouseMove={() => i !== current && setActive(i)}
              onClick={() => run(item)}
            >
              {item.kind === 'command' ? (
                <>
                  <span className="ctx-palette__label">{item.command.label}</span>
                  {item.command.hint && <kbd className="ctx-palette__hint">{item.command.hint}</kbd>}
                </>
              ) : item.kind === 'person' ? (
                <>
                  <span className="ctx-palette__label">@{item.person.displayName}</span>
                  <span className="ctx-palette__hint">{personSubtitle(item.person)}</span>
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
      </div>
    </div>
  );
}
