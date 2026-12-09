import '@blocknote/core/fonts/inter.css';
import '@blocknote/mantine/style.css';
import { de } from '@blocknote/core/locales';
import { BlockNoteView } from '@blocknote/mantine';
import { SuggestionMenuController, useCreateBlockNote, type DefaultReactSuggestionItem } from '@blocknote/react';
import { useEffect, useRef } from 'react';
import type { BlockJson, ContextApi } from '../api/types';
import { normalizeTag } from '../lib/blocks';
import { emptyPerson, personSubtitle, splitName } from '../lib/people';
import { registerFlusher } from '../lib/pendingSaves';
import { formatDay } from '../lib/time';
import { docLinkStore, documentLabel, personStore } from './docLinkStore';
import { schema } from './schema';

export const SAVE_DELAY_MS = 800;

interface Props {
  api: ContextApi;
  documentId: string;
  anchorAt: number;
  initialBlocks: BlockJson[];
  theme: 'light' | 'dark';
  /** Nach jedem erfolgreichen Speichern (z. B. um Tags neu zu laden). */
  onSaved?: () => void;
  onError?: (message: string) => void;
  autoFocus?: boolean;
  /** `false`: schreibgeschützte Ansicht (Historie), speichert nichts. */
  editable?: boolean;
  /** Blöcke, die hervorgehoben werden (geändert gegenüber dem vorherigen Stand). */
  highlight?: string[];
  /** Wird mit einer Funktion belegt, die ausstehende Änderungen sofort speichert. */
  flushRef?: { current: (() => Promise<void>) | null };
}

/**
 * EditorAdapter: einzige Stelle, die BlockNote kennt. Speichert entprellt den kompletten
 * Block-Baum über die API; den Block-Vergleich macht das Backend.
 */
export function Editor({
  api,
  documentId,
  anchorAt,
  initialBlocks,
  theme,
  onSaved,
  onError,
  autoFocus,
  editable = true,
  highlight = [],
  flushRef,
}: Props) {
  const editor = useCreateBlockNote(
    {
      schema,
      dictionary: de,
      // Leere Dokumente: BlockNote legt selbst einen leeren Absatz an.
      initialContent: initialBlocks.length ? (initialBlocks as never) : undefined,
    },
    [documentId],
  );

  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const dirty = useRef(false);
  const cbs = useRef({ onSaved, onError });
  cbs.current = { onSaved, onError };

  const flush = useRef(async () => {});
  flush.current = async () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    if (!dirty.current) return;
    dirty.current = false;
    try {
      await api.saveDocument(documentId, editor.document as unknown as BlockJson[]);
      cbs.current.onSaved?.();
    } catch (e) {
      dirty.current = true;
      cbs.current.onError?.(`Speichern fehlgeschlagen: ${String(e)}`);
    }
  };

  useEffect(() => {
    if (!flushRef) return;
    flushRef.current = () => flush.current();
    return () => {
      flushRef.current = null;
    };
  }, [flushRef]);

  // Vor dem Beenden der App bzw. Verstecken des Fensters sofort speichern (lib/pendingSaves).
  useEffect(() => registerFlusher(() => flush.current()), []);

  useEffect(() => {
    const save = () => void flush.current();
    window.addEventListener('beforeunload', save);
    document.addEventListener('visibilitychange', save);
    if (autoFocus) editor.focus();
    return () => {
      window.removeEventListener('beforeunload', save);
      document.removeEventListener('visibilitychange', save);
      save(); // beim Verlassen des Dokuments sofort speichern
    };
  }, [editor, autoFocus]);

  const onChange = () => {
    if (!editable) return;
    dirty.current = true;
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => void flush.current(), SAVE_DELAY_MS);
  };

  // `@`: Personen und Dokumente; dazu „Neue Person“, wenn kein Name genau passt.
  const linkItems = async (query: string): Promise<DefaultReactSuggestionItem[]> => {
    const [people, docs] = await Promise.all([api.listPeople(query.trim() || undefined), api.suggestDocuments(query, anchorAt, documentId)]);
    docLinkStore.remember(docs);
    personStore.remember(people);
    const mention = (personId: string) => editor.insertInlineContent([{ type: 'personMention', props: { personId } }, ' ']);
    const personItems: DefaultReactSuggestionItem[] = people.slice(0, 6).map((p) => ({
      title: p.displayName,
      subtext: personSubtitle(p) || undefined,
      group: 'Personen',
      onItemClick: () => mention(p.id),
    }));
    const name = query.trim();
    if (name && !people.some((p) => p.displayName.toLowerCase() === name.toLowerCase())) {
      personItems.push({
        title: `Neue Person „${name}“`,
        subtext: 'anlegen und erwähnen',
        group: 'Personen',
        onItemClick: () => {
          api.createPerson({ ...emptyPerson(), ...splitName(name) }).then(
            (p) => {
              personStore.remember([p]);
              mention(p.id);
            },
            (e) => cbs.current.onError?.(`Person konnte nicht angelegt werden: ${String(e)}`),
          );
        },
      });
    }
    const docItems: DefaultReactSuggestionItem[] = docs.map((d) => ({
      title: documentLabel(d),
      subtext: d.title ? formatDay(d.anchorAt) : d.snippet.slice(0, 60),
      group: 'Dokumente',
      onItemClick: () => editor.insertInlineContent([{ type: 'docLink', props: { documentId: d.id } }, ' ']),
    }));
    return [...personItems, ...docItems];
  };

  const tagItems = async (query: string): Promise<DefaultReactSuggestionItem[]> => {
    const q = normalizeTag(query);
    const insert = (name: string) => () => editor.insertInlineContent([{ type: 'tag', props: { name } }, ' ']);
    const known = (await api.allTags()).filter(([t]) => t.includes(q)).slice(0, 8);
    const items: DefaultReactSuggestionItem[] = known.map(([t, n]) => ({
      title: `#${t}`,
      subtext: n === 1 ? '1 Dokument' : `${n} Dokumente`,
      onItemClick: insert(t),
    }));
    if (q && !known.some(([t]) => t === q)) items.unshift({ title: `#${q}`, subtext: 'Neues Tag', onItemClick: insert(q) });
    return items;
  };

  // Hervorhebung über die data-id-Attribute, die BlockNote an jeden Block schreibt.
  const highlightCss = highlight
    .map((id) => `.ctx-editor [data-id="${CSS.escape(id)}"] > .bn-block-content`)
    .join(',\n');

  return (
    <BlockNoteView
      editor={editor}
      theme={theme}
      editable={editable}
      onChange={onChange}
      className={editable ? 'ctx-editor' : 'ctx-editor ctx-editor--readonly'}
    >
      {highlightCss && <style>{`${highlightCss} { background: var(--changed-bg); border-radius: 6px; }`}</style>}
      <SuggestionMenuController triggerCharacter="@" getItems={linkItems} />
      <SuggestionMenuController triggerCharacter="#" getItems={tagItems} />
    </BlockNoteView>
  );
}
