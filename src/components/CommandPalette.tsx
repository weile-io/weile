import { useEffect, useMemo, useRef, useState } from 'react';
import type { WeileApi, DocumentMeta, Person, SearchHit } from '../api/types';
import { documentLabel, documentWhen } from '../editor/docLinkStore';
import { keyLabel } from '../lib/keys';
import { personSubtitle } from '../lib/people';
import { formatLongDay, parseDay } from '../lib/time';
import { t } from '../i18n';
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

/**
 * „gehe zu 3.11.“, „zu gestern“, „springe zu Mo“, „go to yesterday“, „jump to Mon“ → der
 * Datumsteil; sonst die ganze Eingabe. Beide Sprachen, unabhängig von der Oberfläche.
 */
export function dateQuery(q: string): string {
  return q
    .trim()
    .replace(/^(?:(?:gehe?|springe?)\s+)?(?:zu|zum|nach)\s+/i, '')
    .replace(/^(?:go|jump)\s+to\s+/i, '');
}

interface Props {
  api: WeileApi;
  commands: Command[];
  onOpenDocument: (id: string) => void;
  /** Mod+Enter / Mod+Klick: neben dem aktuellen Dokument öffnen; ohne → wie Enter. */
  onOpenDocumentSide?: (id: string) => void;
  onOpenPerson: (id: string) => void;
  onClose: () => void;
  onError: (message: string) => void;
  /** Ist die Eingabe ein Tag („gestern“, „3.11.“, „gehe zu Mo“), wird „Gehe zu …“ angeboten. */
  onGoTo?: (at: number) => void;
  /** „Aufgabe: …“, „Task: …“, „Todo: …“ → Dialog „Neue Aufgabe“ mit diesem Text. */
  onNewTask?: (text: string) => void;
  now?: () => number;
}

/** Text nach „Aufgabe:“, „Task:“ oder „Todo:“ (beide Sprachen), sonst `null`. */
export function taskQuery(q: string): string | null {
  const m = /^\s*(?:aufgabe|task|todo|to-do)\s*:\s*(.*)$/i.exec(q);
  return m ? m[1].trim() : null;
}

type Item =
  | { kind: 'command'; key: string; command: Command }
  | { kind: 'doc'; key: string; doc: DocumentMeta; excerpt?: string }
  | { kind: 'person'; key: string; person: Person };

const PEOPLE = 5;

/** Strg+K bzw. ⌘K: Befehle, Personen und Dokumente (zuletzt bearbeitet bzw. Suchtreffer) per Tastatur. */
export function CommandPalette({ api, commands, onOpenDocument, onOpenDocumentSide, onOpenPerson, onClose, onError, onGoTo, onNewTask, now = Date.now }: Props) {
  const [query, setQuery] = useState('');
  const [recent, setRecent] = useState<DocumentMeta[]>([]);
  const [hits, setHits] = useState<SearchHit[]>([]);
  const [people, setPeople] = useState<Person[]>([]);
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLUListElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    Promise.all([api.listDocuments(), api.listTopics()]).then(
      ([d, topics]) => setRecent([...d, ...topics].sort((a, b) => b.updatedAt - a.updatedAt).slice(0, RECENT)),
      (e) => onError(t('Dokumente konnten nicht geladen werden: {e}', { e: String(e) })),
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
        (e) => onError(t('Suche fehlgeschlagen: {e}', { e: String(e) })),
      );
    }, PALETTE_SEARCH_DELAY_MS);
    return () => {
      alive = false;
      clearTimeout(timer);
    };
  }, [api, query, onError]);

  const items = useMemo<Item[]>(() => {
    const q = query.trim().toLowerCase();
    const at = onGoTo && q ? parseDay(dateQuery(q), now()) : null;
    const jump: Item[] =
      at === null ? [] : [{ kind: 'command', key: 'cmd-goto-day', command: { id: 'goto-day', label: t('Gehe zu {day}', { day: formatLongDay(at) }), run: () => onGoTo!(at) } }];
    const task = onNewTask ? taskQuery(query) : null;
    if (task !== null)
      return [
        {
          kind: 'command',
          key: 'cmd-task-text',
          command: { id: 'task-text', label: task ? t('Neue Aufgabe: {text}', { text: task }) : t('Neue Aufgabe'), run: () => onNewTask!(task) },
        },
      ];
    const cmds = commands
      // Ist schon ein Tag erkannt, sind die festen „Gehe zu …“-Befehle überflüssig.
      .filter((c) => (!q || c.label.toLowerCase().includes(q)) && !(jump.length && c.id.startsWith('goto')))
      .map((c): Item => ({ kind: 'command', key: `cmd-${c.id}`, command: c }));
    const persons = q ? people.map((p): Item => ({ kind: 'person', key: `person-${p.id}`, person: p })) : [];
    const docs = q
      ? hits.map((h): Item => ({ kind: 'doc', key: `doc-${h.id}`, doc: h, excerpt: h.excerpt }))
      : recent.map((d): Item => ({ kind: 'doc', key: `doc-${d.id}`, doc: d }));
    return [...jump, ...cmds, ...persons, ...docs];
  }, [commands, hits, people, recent, query, onGoTo, onNewTask, now]);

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
    else if (item.kind === 'person') onOpenPerson(item.person.id);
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
  const firstPerson = items.findIndex((i) => i.kind === 'person');
  const docHeading = query.trim() ? t('Dokumente') : t('Zuletzt bearbeitet');
  const heading = (i: number, item: Item) =>
    i === firstDoc ? docHeading : i === firstPerson ? t('Personen') : i === 0 && item.kind === 'command' ? t('Befehle') : undefined;

  return (
    <div className="wl-palette__backdrop" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="wl-palette" role="dialog" aria-modal="true" aria-label={t('Befehlspalette')}>
        <input
          ref={inputRef}
          autoFocus
          className="wl-palette__input"
          role="combobox"
          aria-expanded="true"
          aria-controls="wl-palette-list"
          aria-activedescendant={items[current] ? `wl-opt-${items[current].key}` : undefined}
          aria-label={t('Suchen oder Befehl')}
          placeholder={t('Suchen oder Befehl …')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={onKeyDown}
        />
        <ul id="wl-palette-list" ref={listRef} className="wl-palette__list" role="listbox" aria-label={t('Ergebnisse')}>
          {items.map((item, i) => (
            <li
              key={item.key}
              id={`wl-opt-${item.key}`}
              role="option"
              aria-selected={i === current}
              className="wl-palette__item"
              data-heading={heading(i, item)}
              onMouseMove={() => i !== current && setActive(i)}
              onClick={(e) => run(item, e.ctrlKey || e.metaKey)}
            >
              {item.kind === 'command' ? (
                <>
                  <span className="wl-palette__label">{item.command.label}</span>
                  {item.command.hint && <kbd className="wl-palette__hint">{item.command.hint}</kbd>}
                </>
              ) : item.kind === 'person' ? (
                <>
                  <span className="wl-palette__label">@{item.person.displayName}</span>
                  <span className="wl-palette__hint">{personSubtitle(item.person)}</span>
                </>
              ) : (
                <>
                  <span className="wl-palette__label">
                    {documentLabel(item.doc)}
                    {item.excerpt && (
                      <span className="wl-palette__excerpt">
                        <Excerpt text={item.excerpt} />
                      </span>
                    )}
                  </span>
                  <span className="wl-palette__hint">
                    {documentWhen(item.doc)}
                  </span>
                </>
              )}
            </li>
          ))}
        </ul>
        {items.length === 0 && <p className="wl-hint wl-palette__empty">{t('Nichts gefunden.')}</p>}
        {onOpenDocumentSide && firstDoc >= 0 && (
          <p className="wl-palette__foot">
            <kbd>{keyLabel('Mod+Enter')}</kbd> {t('öffnet ein Dokument neben dem aktuellen')}
          </p>
        )}
      </div>
    </div>
  );
}
