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
  EmojiPickerController,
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
import { useEffect, useMemo, useRef, useState, type ComponentProps } from 'react';
import { createPortal } from 'react-dom';
import { DuePicker } from '../components/DuePicker';
import type { BlockJson } from '../api/types';
import { applyTaskEdit, normalizeTag, replaceStatus, TASK_TYPE, taskEditApplied } from '../lib/blocks';
import { statusLabel } from '../lib/taskStatus';
import { emptyPerson, personSubtitle, splitName } from '../lib/people';
import { formatDay, localTimeZone } from '../lib/time';
import { applySteps, asShown, editBlock, holdScroll, isBusy, renameDoubles, watchDrag } from './adopt';
import { docLinkStore, documentLabel, personStore } from './docLinkStore';
import { attachmentBlock } from './attachments';
import { loadable } from './loadable';
import { linkHome, pasteLink } from './bookmark';
import { popoverPosition, popoverRoot } from './popover';
import { schema } from './schema';
import { useSaving, type SavingProps } from './useSaving';

const NO_CONFLICTS: readonly string[] = [];

/** Der Inhalt eines Blocks ohne seine Kinder; bei aufklappbaren und eigenen Blöcken (Datei, Bild) liegt er tiefer. */
const contentOf = (id: string) => ['', ' > .react-renderer', ' > .bn-toggle-wrapper > .bn-toggle-slot'].map((inner) => `.wl-editor .bn-block[data-id="${CSS.escape(id)}"]${inner} > .bn-block-content`);

export interface EditorProps extends SavingProps {
  anchorAt: number;
  theme: 'light' | 'dark';
  autoFocus?: boolean;
  /** `false`: schreibgeschützte Ansicht (Historie), speichert nichts. */
  editable?: boolean;
  /** Blöcke, die hervorgehoben werden (geändert gegenüber dem vorherigen Stand). */
  highlight?: string[];
  /** Blöcke, die als entfernt markiert werden (durchgestrichen, nur in der Historie). */
  removed?: string[];
  /** Blöcke, an denen zwischen Fassungen zu wählen ist: ein Strich am Rand, der `onConflict` öffnet. */
  conflicts?: readonly string[];
  onConflict?: (blockId: string) => void;
  /** Block, zu dem beim Öffnen gesprungen wird (Cursor ans Ende, kurz hervorgehoben). */
  focusBlockId?: string;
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

/**
 * Die Auswahl der Emojis geht nur am Zeilenanfang und nach einem Leerzeichen auf: In „12:30“ oder „Thema:Haus“ ersetzte sie
 * bei Enter sonst den Text.
 */
const atWordStart: ComponentProps<typeof EmojiPickerController>['shouldOpen'] = ({ selection: { $from } }) =>
  /(^|\s)$/.test($from.parent.textBetween(0, $from.parentOffset, null, (leaf) => (leaf.type.name === 'hardBreak' ? '\n' : '\ufffc')));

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

/** EditorAdapter: einzige Stelle, die BlockNote kennt. Speichern und Übernehmen: `useSaving`. */
export function Editor({
  api,
  documentId,
  anchorAt,
  initialBlocks,
  heads,
  titleBase,
  theme,
  onSaved,
  onError,
  onMerged,
  onAdopted,
  onLive,
  onLost,
  onGone,
  unsavedRef,
  autoFocus,
  editable = true,
  highlight = [],
  removed = [],
  conflicts = NO_CONFLICTS,
  onConflict,
  ownChoices,
  focusBlockId,
  flushRef,
  onBlockHistory,
  filesRef,
  editRef,
}: EditorProps) {
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const shownBlocks = useMemo(() => loadable(initialBlocks), [documentId]);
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
          errors.current?.(t('„{name}“ konnte nicht gespeichert werden: {e}', { name: file.name, e: String(e) }));
          if (blockId) setTimeout(() => editor.getBlock(blockId) && editor.removeBlocks([blockId]));
          throw e;
        }
      },
      resolveFileUrl: async (url: string) => api.attachmentUrl(url),
      pasteHandler: ({ event, editor, defaultPasteHandler }) => pasteLink(editor, event.clipboardData?.getData('text/plain') ?? '') || defaultPasteHandler(),
      // Leere Dokumente: BlockNote legt selbst einen leeren Absatz an.
      initialContent: shownBlocks.length ? (shownBlocks as never) : undefined,
    },
    [documentId],
  );

  useEffect(() => linkHome(editor as never, documentId), [editor, documentId]);

  const dragging = useRef((): boolean => false);
  useEffect(() => {
    const drag = watchDrag();
    dragging.current = drag.active;
    return drag.stop;
  }, [editor]);

  const { adopting, changed, fromOutside, saveNow } = useSaving(
    {
      key: editor,
      document: () => editor.document as unknown as BlockJson[],
      get: (id) => editor.getBlock(id) as unknown as BlockJson | undefined,
      asShown: (blocks, live) => asShown(editor, blocks, live),
      apply: (steps) => holdScroll(editor.domElement, () => applySteps(editor, steps)),
      busy: () => isBusy(editor, dragging.current()),
      beforeSave: (isKnown) => renameDoubles(editor, isKnown),
    },
    { api, documentId, initialBlocks, heads, titleBase, onSaved, onError, onMerged, onAdopted, onLive, onLost, onGone, unsavedRef, ownChoices, flushRef },
  );
  const errors = useRef(onError);
  errors.current = onError;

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
          errors.current?.(t('„{name}“ konnte nicht gespeichert werden: {e}', { name: file.name, e: String(e) }));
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
      editBlock(editor, { ...(block as unknown as BlockJson), content });
      await saveNow(); // gleich, statt nach der Pause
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
      fromOutside(() => {
        const missing = loadable(blocks).filter((b) => !editor.getBlock(b.id));
        if (!missing.length) return;
        const doc = editor.document;
        const last = doc[doc.length - 1];
        const emptyLast = last?.type === 'paragraph' && Array.isArray(last.content) && last.content.length === 0;
        editor.insertBlocks(missing as never, last, emptyLast ? 'before' : 'after');
      });
    });
  }, [api, editor, documentId, editable]);

  // Phase oder Fälligkeit aus Aufgabenliste/Board, während das Dokument hier offen ist: übernehmen
  // (Text im Block bleibt, wie er hier steht) und gleich speichern.
  useEffect(() => {
    if (!editable) return;
    return api.onTaskEdited(({ id, blockId, edit }) => {
      if (id !== documentId) return;
      fromOutside(() => {
        const block = editor.getBlock(blockId) as unknown as BlockJson | undefined;
        if (block && !taskEditApplied(block, edit)) editBlock(editor, { ...block, ...applyTaskEdit(block, edit) });
      });
    });
  }, [api, editor, documentId, editable]);

  useEffect(() => {
    if (autoFocus) editor.focus();
  }, [editor, autoFocus]);

  const onChange = () => {
    if (editable && !adopting()) changed();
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
            (e) => errors.current?.(t('Person konnte nicht angelegt werden: {e}', { e: String(e) })),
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
            (e) => errors.current?.(t('Thema konnte nicht angelegt werden: {e}', { e: String(e) })),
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
    // In Zugeklapptem wäre er nicht zu sehen.
    for (let up = el?.parentElement?.closest('.bn-toggle-wrapper'); up; up = up.parentElement?.closest('.bn-toggle-wrapper'))
      up.querySelector<HTMLElement>(':scope > .bn-toggle-button[aria-expanded="false"]')?.click();
    el?.scrollIntoView?.({ block: 'center' });
    setFlash(focusBlockId);
    const timer = setTimeout(() => setFlash(null), 2500);
    return () => clearTimeout(timer);
  }, [editor, focusBlockId]);

  // Immer dieselbe Komponente: Sonst baut jedes Zeichnen der Ansicht den Griff neu auf, an dem gerade gezogen wird oder ein
  // Menü offen ist.
  const openHistory = useRef(onBlockHistory);
  openHistory.current = onBlockHistory;
  const [sideMenu] = useState(() => (props: SideMenuProps) => (
    <SideMenu {...props}>
      <AddBlockButton />
      <DragHandleButton {...props} />
      <HistoryButton onOpen={(id) => openHistory.current?.(id)} />
    </SideMenu>
  ));

  // Hervorhebung über die data-id-Attribute, die BlockNote an jeden Block schreibt.
  const highlightCss = highlight
    .map((id) => `.wl-editor [data-id="${CSS.escape(id)}"] > .bn-block-content`)
    .join(',\n');
  // Der Strich liegt rechts neben dem Text: Links öffnet sich das Seitenmenü. Als Stil gehört er nicht zum Inhalt.
  const conflictCss = conflicts.flatMap(contentOf);
  const strip = (e: React.MouseEvent): string | null => {
    if (!conflicts.length || !onConflict || !(e.target instanceof Element) || !e.target.matches('.bn-block-content')) return null;
    const id = e.target.closest('.bn-block[data-id]')?.getAttribute('data-id');
    return id && conflicts.includes(id) && e.clientX >= e.target.getBoundingClientRect().right ? id : null;
  };
  const removedCss = removed.map((id) => `.wl-editor [data-id="${CSS.escape(id)}"] > .bn-block-content`).join(',\n');

  return (
    <BlockNoteView
      editor={editor}
      theme={theme}
      editable={editable}
      onChange={onChange}
      slashMenu={false}
      emojiPicker={false}
      sideMenu={!onBlockHistory}
      className={editable ? 'wl-editor' : 'wl-editor wl-editor--readonly'}
      // Vor dem Editor: Der setzte sonst den Cursor in den Block.
      onMouseDownCapture={(e) => {
        if (strip(e) === null) return;
        e.preventDefault();
        e.stopPropagation();
      }}
      onClickCapture={(e) => {
        const id = strip(e);
        if (id !== null) onConflict!(id);
      }}
      onKeyDownCapture={(e) => {
        // Strg/⌘+Umschalt+H: Verlauf des Blocks, in dem der Cursor steht.
        if (onBlockHistory && editable && (e.metaKey || e.ctrlKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === 'h') {
          e.preventDefault();
          e.stopPropagation();
          onBlockHistory(editor.getTextCursorPosition().block.id);
        }
      }}
    >
      {onBlockHistory && <SideMenuController sideMenu={sideMenu} />}
      {flash && (
        <style>{`${contentOf(flash).join(',')} { animation: wl-flash 2.5s ease-out; border-radius: 6px; }`}</style>
      )}
      {conflictCss.length > 0 && (
        <style>{`${conflictCss.join(',')} { position: relative; }
${conflictCss.map((c) => `${c}::after`).join(',')} { content: ''; position: absolute; top: 0; bottom: 0; left: 100%; width: 24px; cursor: pointer; background: linear-gradient(var(--conflict), var(--conflict)) 8px 50% / 4px calc(100% - 4px) no-repeat; }
@media print { ${conflictCss.map((c) => `${c}::after`).join(',')} { display: none; } }`}</style>
      )}
      {highlightCss && <style>{`${highlightCss} { background: var(--changed-bg); border-radius: 6px; }`}</style>}
      {removedCss && (
        <style>{`${removedCss} { background: var(--removed-bg); border-radius: 6px; text-decoration: line-through; text-decoration-color: var(--danger); opacity: 0.8; }`}</style>
      )}
      <SuggestionMenuController triggerCharacter="@" getItems={linkItems} />
      <SuggestionMenuController triggerCharacter="#" getItems={tagItems} />
      <SuggestionMenuController triggerCharacter="/" getItems={slashItems} />
      <EmojiPickerController triggerCharacter=":" shouldOpen={atWordStart} />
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
