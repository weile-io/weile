import '@blocknote/core/fonts/inter.css';
import '@blocknote/mantine/style.css';
import { de, en } from '@blocknote/core/locales';
import { getLang, t, tn } from '../i18n';
import { BlockNoteView } from '@blocknote/mantine';
import { filterSuggestionItems } from '@blocknote/core';
import { SideMenuExtension } from '@blocknote/core/extensions';
import {
  AddBlockButton,
  DragHandleButton,
  SideMenu,
  SideMenuController,
  SuggestionMenuController,
  getDefaultReactSlashMenuItems,
  useBlockNoteEditor,
  useComponentsContext,
  useCreateBlockNote,
  useExtensionState,
  type DefaultReactSuggestionItem,
  type SideMenuProps,
} from '@blocknote/react';
import { useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { DuePicker } from '../components/DuePicker';
import type { BlockJson, WeileApi } from '../api/types';
import { applyTaskEdit, normalizeTag, replaceStatus, TASK_TYPE, taskEditApplied } from '../lib/blocks';
import { statusLabel } from '../lib/taskStatus';
import { emptyPerson, personSubtitle, splitName } from '../lib/people';
import { markFailed, markPending, markSaved, registerFlusher, trackSave } from '../lib/pendingSaves';
import { formatDay, localTimeZone } from '../lib/time';
import { docLinkStore, documentLabel, personStore } from './docLinkStore';
import { attachmentBlock } from './attachments';
import { plainText } from './plainText';
import { popoverPosition, popoverRoot, schema } from './schema';

export const SAVE_DELAY_MS = 800;

interface Props {
  api: WeileApi;
  documentId: string;
  anchorAt: number;
  initialBlocks: BlockJson[];
  theme: 'light' | 'dark';
  /**
   * Nach jedem Speichern, das etwas geändert hat (z. B. um Tags neu zu laden). `deferred`: Speichern
   * nach einer Tipp-Pause; wer darauf teure Dinge neu lädt, sollte das selbst noch etwas aufschieben.
   */
  onSaved?: (deferred: boolean) => void;
  onError?: (message: string) => void;
  /** Dieser Inhalt ist jetzt gespeichert. */
  onStored?: (blocks: BlockJson[]) => void;
  /** Das Speichern beim Schließen des Editors scheiterte; der Text steht danach nirgends mehr. */
  onLost?: (text: string) => void;
  /** Wird mit einer Funktion belegt, die den Text liefert, solange er nicht gespeichert ist. */
  unsavedRef?: { current: (() => string | null) | null };
  autoFocus?: boolean;
  /** `false`: schreibgeschützte Ansicht (Historie), speichert nichts. */
  editable?: boolean;
  /** Blöcke, die hervorgehoben werden (geändert gegenüber dem vorherigen Stand). */
  highlight?: string[];
  /** Blöcke, die als entfernt markiert werden (durchgestrichen, nur in der Historie). */
  removed?: string[];
  /** Block, zu dem beim Öffnen gesprungen wird (Cursor ans Ende, kurz hervorgehoben). */
  focusBlockId?: string;
  /** Wird mit einer Funktion belegt, die ausstehende Änderungen sofort speichert. */
  flushRef?: { current: (() => Promise<void>) | null };
  /** Verlauf eines Blocks zeigen (Uhr im Seitenmenü oder Strg/⌘+Umschalt+H). */
  onBlockHistory?: (blockId: string) => void;
  /** Wird mit einer Funktion belegt, die Dateien als Anhänge ans Ende des Dokuments setzt. */
  filesRef?: { current: ((files: File[]) => Promise<void>) | null };
  /**
   * Wird mit einer Funktion belegt, die den Inhalt eines Blocks umformt und sofort speichert
   * (z. B. einen Namen zur Erwähnung machen); `false`, wenn Block oder Treffer fehlen.
   */
  editRef?: { current: EditBlock | null };
}

export type EditBlock = (blockId: string, transform: (content: unknown) => unknown | null) => Promise<boolean>;

const ClockIcon = () => (
  <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
    <circle cx="12" cy="12" r="9" />
    <path d="M12 7v5l3 2" />
  </svg>
);

/** Zusätzlicher Knopf im Seitenmenü eines Blocks: Verlauf dieses Blocks. */
function HistoryButton({ onOpen }: { onOpen: (blockId: string) => void }) {
  const Components = useComponentsContext()!;
  const editor = useBlockNoteEditor();
  const block = useExtensionState(SideMenuExtension, { editor, selector: (state) => state?.block });
  if (!block) return null;
  return (
    <Components.SideMenu.Button
      className="bn-button wl-sidemenu-history"
      label={t('Verlauf dieses Blocks')}
      icon={<ClockIcon />}
      onClick={() => onOpen(block.id)}
    />
  );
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
  onStored,
  onLost,
  unsavedRef,
  autoFocus,
  editable = true,
  highlight = [],
  removed = [],
  focusBlockId,
  flushRef,
  onBlockHistory,
  filesRef,
  editRef,
}: Props) {
  const editor = useCreateBlockNote(
    {
      schema,
      // Sprache wird beim Anlegen festgelegt; nach einem Wechsel gilt sie ab dem nächsten Öffnen.
      dictionary: getLang() === 'de' ? de : en,
      // Anhänge (F23): Reinziehen und Einfügen von Dateien speichert sie über die API.
      uploadFile: async (file: File, blockId?: string) => {
        try {
          const added = await api.addAttachment(file);
          return { props: { url: added.url, name: file.name } };
        } catch (e) {
          cbs.current.onError?.(t('„{name}“ konnte nicht gespeichert werden: {e}', { name: file.name, e: String(e) }));
          if (blockId) setTimeout(() => editor.getBlock(blockId) && editor.removeBlocks([blockId]));
          throw e;
        }
      },
      resolveFileUrl: async (url: string) => api.attachmentUrl(url),
      // Leere Dokumente: BlockNote legt selbst einen leeren Absatz an.
      initialContent: initialBlocks.length ? (initialBlocks as never) : undefined,
    },
    [documentId],
  );

  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const dirty = useRef(false);
  const gone = useRef(false);
  const cbs = useRef({ onSaved, onError, onStored, onLost });
  cbs.current = { onSaved, onError, onStored, onLost };

  const flush = useRef(async (_deferred = true) => {});
  flush.current = async (deferred = true) => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    if (!dirty.current) return;
    dirty.current = false;
    const blocks = editor.document as unknown as BlockJson[];
    try {
      const result = await trackSave(api.saveDocument(documentId, blocks));
      cbs.current.onStored?.(blocks);
      if (!dirty.current) markSaved(`doc:${documentId}`);
      // Nichts geändert (z. B. getippt und wieder gelöscht): nichts neu zu laden.
      const changed = result.created.length + result.updated.length + result.deleted.length > 0 || result.structureChanged;
      if (changed) cbs.current.onSaved?.(deferred);
    } catch (e) {
      dirty.current = true;
      if (gone.current) cbs.current.onLost?.(plainText(blocks));
      markFailed(`doc:${documentId}`);
      cbs.current.onError?.(t('Speichern fehlgeschlagen: {e}', { e: String(e) }));
    }
  };

  useEffect(() => {
    if (!flushRef) return;
    flushRef.current = () => flush.current();
    return () => {
      flushRef.current = null;
    };
  }, [flushRef]);

  useEffect(() => {
    if (!unsavedRef) return;
    unsavedRef.current = () => (dirty.current ? plainText(editor.document as unknown as BlockJson[]) : null);
    return () => {
      unsavedRef.current = null;
    };
  }, [unsavedRef, editor]);

  // Dateien, die neben dem Text losgelassen wurden: ans Ende (vor einen leeren letzten Absatz).
  useEffect(() => {
    if (!filesRef) return;
    filesRef.current = async (files) => {
      for (const file of files) {
        try {
          const block = attachmentBlock(await api.addAttachment(file), file.name);
          const doc = editor.document;
          const last = doc[doc.length - 1];
          const emptyLast = last?.type === 'paragraph' && Array.isArray(last.content) && last.content.length === 0;
          editor.insertBlocks([block as never], last, emptyLast ? 'before' : 'after');
        } catch (e) {
          cbs.current.onError?.(t('„{name}“ konnte nicht gespeichert werden: {e}', { name: file.name, e: String(e) }));
        }
      }
    };
    return () => {
      filesRef.current = null;
    };
  }, [filesRef, api, editor]);

  useEffect(() => {
    if (!editRef) return;
    editRef.current = async (blockId, transform) => {
      const block = editor.getBlock(blockId);
      if (!block) return false;
      const content = transform(block.content);
      if (content === null) return false;
      editor.updateBlock(blockId, { content: content as never });
      // onChange von BlockNote hat `dirty` gesetzt; gleich speichern statt nach der Pause.
      dirty.current = true;
      await flush.current(false);
      return true;
    };
    return () => {
      editRef.current = null;
    };
  }, [editRef, editor]);

  // Von außen angehängte Blöcke (Dialog „Neue Aufgabe“): einfügen und gleich speichern, damit
  // das Backend sie nicht mehr nachträgt (open_docs.rs). Schon vorhandene nicht doppelt.
  useEffect(() => {
    if (!editable) return;
    return api.onBlocksAppended(({ id, blocks }) => {
      if (id !== documentId) return;
      const missing = blocks.filter((b) => !editor.getBlock(b.id));
      if (!missing.length) return;
      const doc = editor.document;
      const last = doc[doc.length - 1];
      const emptyLast = last?.type === 'paragraph' && Array.isArray(last.content) && last.content.length === 0;
      editor.insertBlocks(missing as never, last, emptyLast ? 'before' : 'after');
      dirty.current = true;
      void flush.current(false);
    });
  }, [api, editor, documentId, editable]);

  // Phase oder Fälligkeit aus Aufgabenliste/Board, während das Dokument hier offen ist: übernehmen
  // (Text im Block bleibt, wie er hier steht) und gleich speichern.
  useEffect(() => {
    if (!editable) return;
    return api.onTaskEdited(({ id, blockId, edit }) => {
      if (id !== documentId) return;
      const block = editor.getBlock(blockId);
      if (!block || taskEditApplied(block as unknown as BlockJson, edit)) return;
      editor.updateBlock(blockId, applyTaskEdit(block as unknown as BlockJson, edit) as never);
      dirty.current = true;
      void flush.current(false);
    });
  }, [api, editor, documentId, editable]);

  // Vor dem Beenden der App bzw. Verstecken des Fensters sofort speichern (lib/pendingSaves).
  useEffect(() => registerFlusher(() => flush.current()), []);

  useEffect(() => {
    const save = () => void flush.current();
    window.addEventListener('beforeunload', save);
    document.addEventListener('visibilitychange', save);
    if (autoFocus) editor.focus();
    gone.current = false;
    return () => {
      gone.current = true;
      window.removeEventListener('beforeunload', save);
      document.removeEventListener('visibilitychange', save);
      save(); // beim Verlassen des Dokuments sofort speichern
    };
  }, [editor, autoFocus]);

  const onChange = () => {
    if (!editable) return;
    dirty.current = true;
    markPending(`doc:${documentId}`);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => void flush.current(), SAVE_DELAY_MS);
  };

  // `@`: Personen, Themen und Dokumente; am Ende „Neue Person“/„Neues Thema“, wenn kein Name genau passt.
  const linkItems = async (query: string): Promise<DefaultReactSuggestionItem[]> => {
    const [people, docs] = await Promise.all([api.listPeople(query.trim() || undefined), api.suggestDocuments(query, anchorAt, documentId)]);
    docLinkStore.remember(docs);
    personStore.remember(people);
    const mention = (personId: string) => editor.insertInlineContent([{ type: 'personMention', props: { personId } }, ' ']);
    const personItems: DefaultReactSuggestionItem[] = people.slice(0, 6).map((p) => ({
      title: p.displayName,
      subtext: personSubtitle(p) || undefined,
      group: t('Personen'),
      onItemClick: () => mention(p.id),
    }));
    const name = query.trim();
    const createItems: DefaultReactSuggestionItem[] = [];
    if (name && !people.some((p) => p.displayName.toLowerCase() === name.toLowerCase())) {
      createItems.push({
        title: t('Neue Person „{name}“', { name }),
        subtext: t('anlegen und erwähnen'),
        group: t('Neu anlegen'),
        onItemClick: () => {
          api.createPerson({ ...emptyPerson(), ...splitName(name) }).then(
            (p) => {
              personStore.remember([p]);
              mention(p.id);
            },
            (e) => cbs.current.onError?.(t('Person konnte nicht angelegt werden: {e}', { e: String(e) })),
          );
        },
      });
    }
    const link = (id: string) => editor.insertInlineContent([{ type: 'docLink', props: { documentId: id } }, ' ']);
    const topics = docs.filter((d) => d.kind === 'topic');
    const topicItems: DefaultReactSuggestionItem[] = topics.map((d) => ({
      title: documentLabel(d),
      subtext: d.snippet.slice(0, 60) || undefined,
      group: t('Themen'),
      onItemClick: () => link(d.id),
    }));
    // „Neues Thema“ nur, wenn weder ein Thema noch eine Person genau so heißt.
    if (name && !topics.some((d) => d.title.trim().toLowerCase() === name.toLowerCase()) && !people.some((p) => p.displayName.toLowerCase() === name.toLowerCase())) {
      createItems.push({
        title: t('Neues Thema „{name}“', { name }),
        subtext: t('anlegen und verlinken'),
        group: t('Neu anlegen'),
        onItemClick: () => {
          api.createTopic(localTimeZone(), name).then(
            (m) => {
              docLinkStore.remember([m]);
              link(m.id);
            },
            (e) => cbs.current.onError?.(t('Thema konnte nicht angelegt werden: {e}', { e: String(e) })),
          );
        },
      });
    }
    const docItems: DefaultReactSuggestionItem[] = docs
      .filter((d) => d.kind !== 'topic')
      .map((d) => ({
        title: documentLabel(d),
        subtext: d.title ? formatDay(d.anchorAt) : d.snippet.slice(0, 60),
        group: t('Dokumente'),
        onItemClick: () => link(d.id),
      }));
    // Treffer zuerst; Anlegen steht am Ende, damit Enter nicht versehentlich ein Duplikat anlegt.
    return [...personItems, ...topicItems, ...docItems, ...createItems];
  };

  const tagItems = async (query: string): Promise<DefaultReactSuggestionItem[]> => {
    const q = normalizeTag(query);
    const insert = (name: string) => () => editor.insertInlineContent([{ type: 'tag', props: { name } }, ' ']);
    const known = (await api.allTags()).filter(([tag]) => tag.includes(q)).slice(0, 8);
    const items: DefaultReactSuggestionItem[] = known.map(([tag, n]) => ({
      title: `#${tag}`,
      subtext: tn(n, '1 Dokument', '{n} Dokumente'),
      onItemClick: insert(tag),
    }));
    if (q && !known.some(([tag]) => tag === q)) items.unshift({ title: `#${q}`, subtext: t('Neues Tag'), onItemClick: insert(q) });
    return items;
  };

  // Fälligkeit über das Slash-Menü: erst Datum wählen, dann an der Cursorposition einfügen.
  const [duePrompt, setDuePrompt] = useState<{ left: number; bottom: number } | null>(null);
  const slashItems = async (query: string): Promise<DefaultReactSuggestionItem[]> => {
    const due: DefaultReactSuggestionItem = {
      title: t('Fälligkeit'),
      subtext: t('Datum für eine Aufgabe, z. B. morgen oder Fr 14 Uhr'),
      aliases: ['fällig', 'faellig', 'due', 'datum', 'date', 'termin', 'deadline', 'bis', 'until'],
      group: t('Aufgaben'),
      onItemClick: () => {
        const r = window.getSelection()?.rangeCount ? window.getSelection()!.getRangeAt(0).getBoundingClientRect() : null;
        setDuePrompt(r && (r.left || r.bottom) ? { left: r.left, bottom: r.bottom } : { left: 120, bottom: 160 });
      },
    };
    // Phase für das Board: macht den Block zur Aufgabe (falls nötig) und setzt den Chip.
    const phase = (status: 'inProgress' | 'pending', aliases: string[]): DefaultReactSuggestionItem => ({
      title: statusLabel(status),
      subtext: status === 'inProgress' ? t('Aufgabe als „in Arbeit“ markieren') : t('Aufgabe wartet auf jemanden oder etwas'),
      aliases: ['status', 'kanban', 'board', ...aliases],
      group: t('Aufgaben'),
      onItemClick: () => {
        const block = editor.getTextCursorPosition().block;
        if (!Array.isArray(block.content)) return; // Tabellen, Bilder usw. werden keine Aufgabe
        editor.updateBlock(block, {
          type: TASK_TYPE,
          props: { checked: false },
          content: replaceStatus(block.content, status),
        } as never);
      },
    });
    const phases = [phase('inProgress', ['in arbeit', 'arbeit', 'doing', 'progress', 'wip']), phase('pending', ['wartet', 'warten', 'waiting', 'pending', 'blocked'])];
    return filterSuggestionItems([...getDefaultReactSlashMenuItems(editor), due, ...phases], query);
  };

  // Sprung zu einem Block (aus der Aufgabenliste): Cursor ans Ende, sichtbar machen, kurz aufleuchten.
  const [flash, setFlash] = useState<string | null>(null);
  useEffect(() => {
    if (!focusBlockId || !editor.getBlock(focusBlockId)) return;
    editor.setTextCursorPosition(focusBlockId, 'end');
    editor.focus();
    const el = document.querySelector(`.wl-editor [data-id="${CSS.escape(focusBlockId)}"]`);
    el?.scrollIntoView?.({ block: 'center' });
    setFlash(focusBlockId);
    const timer = setTimeout(() => setFlash(null), 2500);
    return () => clearTimeout(timer);
  }, [editor, focusBlockId]);

  // Hervorhebung über die data-id-Attribute, die BlockNote an jeden Block schreibt.
  const highlightCss = highlight
    .map((id) => `.wl-editor [data-id="${CSS.escape(id)}"] > .bn-block-content`)
    .join(',\n');
  const removedCss = removed.map((id) => `.wl-editor [data-id="${CSS.escape(id)}"] > .bn-block-content`).join(',\n');

  return (
    <BlockNoteView
      editor={editor}
      theme={theme}
      editable={editable}
      onChange={onChange}
      slashMenu={false}
      sideMenu={!onBlockHistory}
      className={editable ? 'wl-editor' : 'wl-editor wl-editor--readonly'}
      onKeyDownCapture={(e) => {
        // Strg/⌘+Umschalt+H: Verlauf des Blocks, in dem der Cursor steht.
        if (onBlockHistory && editable && (e.metaKey || e.ctrlKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'h') {
          e.preventDefault();
          e.stopPropagation();
          onBlockHistory(editor.getTextCursorPosition().block.id);
        }
      }}
    >
      {onBlockHistory && (
        <SideMenuController
          sideMenu={(props: SideMenuProps) => (
            <SideMenu {...props}>
              <AddBlockButton />
              <DragHandleButton {...props} />
              <HistoryButton onOpen={onBlockHistory} />
            </SideMenu>
          )}
        />
      )}
      {flash && (
        <style>{`.wl-editor [data-id="${CSS.escape(flash)}"] > .bn-block-content { animation: wl-flash 2.5s ease-out; border-radius: 6px; }`}</style>
      )}
      {highlightCss && <style>{`${highlightCss} { background: var(--changed-bg); border-radius: 6px; }`}</style>}
      {removedCss && (
        <style>{`${removedCss} { background: var(--removed-bg); border-radius: 6px; text-decoration: line-through; text-decoration-color: var(--danger); opacity: 0.8; }`}</style>
      )}
      <SuggestionMenuController triggerCharacter="@" getItems={linkItems} />
      <SuggestionMenuController triggerCharacter="#" getItems={tagItems} />
      <SuggestionMenuController triggerCharacter="/" getItems={slashItems} />
      {duePrompt &&
        createPortal(
          <div style={popoverPosition(duePrompt)}>
            <DuePicker
              value={null}
              now={Date.now}
              onApply={(d) => {
                setDuePrompt(null);
                editor.focus();
                editor.insertInlineContent([{ type: 'due', props: { at: d.at, allDay: d.allDay, tz: localTimeZone() } }, ' ']);
              }}
              onCancel={() => {
                setDuePrompt(null);
                editor.focus();
              }}
            />
          </div>,
          popoverRoot(),
        )}
    </BlockNoteView>
  );
}
