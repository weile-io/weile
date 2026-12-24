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
import type { AdoptedOver, BlockJson, DocumentHeads, LoadedDocument, MergedDocument, SaveBase, WeileApi } from '../api/types';
import { applyTaskEdit, blockKey, normalizeTag, replaceStatus, TASK_TYPE, taskEditApplied } from '../lib/blocks';
import { adoptedOver, editBase, mergedBase, savedBase, saveBase, toSend, type EditBase } from '../lib/editBase';
import { onlyChoices, type OwnChoice } from '../lib/conflicts';
import { liveMerge } from '../lib/liveMerge';
import { statusLabel } from '../lib/taskStatus';
import { emptyPerson, personSubtitle, splitName } from '../lib/people';
import { ADOPT_PAUSE_MS, markFailed, markPending, markSaved, registerFlusher, reportFailure, trackSave } from '../lib/pendingSaves';
import { documentNotFound } from '../lib/questions';
import { formatDay, localTimeZone } from '../lib/time';
import { applySteps, asShown, editBlock, holdScroll, isBusy, renameDoubles, watchDrag } from './adopt';
import { docLinkStore, documentLabel, personStore } from './docLinkStore';
import { attachmentBlock } from './attachments';
import { loadable } from './loadable';
import { plainText } from './plainText';
import { popoverPosition, popoverRoot, schema } from './schema';

export const SAVE_DELAY_MS = 800;
const NO_CONFLICTS: readonly string[] = [];

/** Der Inhalt eines Blocks ohne seine Kinder; bei aufklappbaren und eigenen Blöcken (Datei, Bild) liegt er tiefer. */
const contentOf = (id: string) => ['', ' > .react-renderer', ' > .bn-toggle-wrapper > .bn-toggle-slot'].map((inner) => `.wl-editor .bn-block[data-id="${CSS.escape(id)}"]${inner} > .bn-block-content`);

interface Props {
  api: WeileApi;
  documentId: string;
  anchorAt: number;
  initialBlocks: BlockJson[];
  /** Marken zu `initialBlocks`, zusammen geladen. Ohne sie speichert der Editor nichts (Historie). */
  heads?: DocumentHeads;
  /** Marke des Titels; die Ansicht führt sie, weil sie den Titel speichert. */
  titleBase?: { readonly current: { heads: string } };
  theme: 'light' | 'dark';
  /**
   * Nach jedem Speichern, das etwas geändert hat (z. B. um Tags neu zu laden). `deferred`: Speichern
   * nach einer Tipp-Pause; wer darauf teure Dinge neu lädt, sollte das selbst noch etwas aufschieben.
   */
  onSaved?: (deferred: boolean) => void;
  onError?: (message: string) => void;
  /** Eine Speicherung brachte mehr zurück als das Gesendete; der Editor übernimmt die Blöcke selbst. */
  onMerged?: (merged: MergedDocument) => void;
  /**
   * Der Editor hat einen Stand der Bibliothek übernommen; `changed`: Man sieht jetzt etwas, das nicht hier eingegeben
   * wurde. `over`: für `syncAdoptedFrom`; `null`: Es war nur die eigene Wahl (`ownChoices`).
   */
  onAdopted?: (changed: boolean, over: AdoptedOver | null) => void;
  /** Hier gewählte Fassung eines Blocks, bis der Editor sie zeigt; dann `null`. */
  ownChoices?: { current: OwnChoice[] };
  /** Der bearbeitbare Editor ist da bzw. (`null`) wieder weg. */
  onLive?: (editor: LiveEditor | null) => void;
  /** Das Speichern beim Schließen des Editors scheiterte; der Text steht danach nirgends mehr. */
  onLost?: (text: string) => void;
  /** Das Speichern ergab: Die Notiz ist endgültig gelöscht. */
  onGone?: () => void;
  /** Wird mit einer Funktion belegt, die den Text liefert, solange er nicht gespeichert ist; mit `sending` auch, was gerade geschrieben wird. */
  unsavedRef?: { current: ((sending?: boolean) => string | null) | null };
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

export interface LiveEditor {
  /**
   * Speichert Offenes, lädt mit `load` und übernimmt den Stand nach der Tipp-Pause. `clean`: Hier steht nichts, was darin
   * fehlt.
   */
  refresh: (load: () => Promise<LoadedDocument>) => Promise<{ doc: LoadedDocument; clean: boolean }>;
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

/**
 * EditorAdapter: einzige Stelle, die BlockNote kennt. Speichert entprellt den kompletten
 * Block-Baum über die API; den Block-Vergleich macht das Backend.
 */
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
}: Props) {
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
          cbs.current.onError?.(t('„{name}“ konnte nicht gespeichert werden: {e}', { name: file.name, e: String(e) }));
          if (blockId) setTimeout(() => editor.getBlock(blockId) && editor.removeBlocks([blockId]));
          throw e;
        }
      },
      resolveFileUrl: async (url: string) => api.attachmentUrl(url),
      // Leere Dokumente: BlockNote legt selbst einen leeren Absatz an.
      initialContent: shownBlocks.length ? (shownBlocks as never) : undefined,
    },
    [documentId],
  );

  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const dirty = useRef(false);
  const gone = useRef(false);
  const cbs = useRef({ onSaved, onError, onMerged, onAdopted, onLost, onGone });
  cbs.current = { onSaved, onError, onMerged, onAdopted, onLost, onGone };

  // Wovon die nächste Speicherung ausgeht (lib/editBase). Der leere Absatz, den BlockNote für eine leere Notiz anlegt,
  // steht in keiner Bibliothek und gehört nicht dazu: Er ist neu, sobald gespeichert wird.
  const baseOf = useRef<unknown>(null);
  const base = useRef<EditBase | null>(null);
  // Der Stand der letzten Übernahme, ohne die eigenen Speicherungen seither: Dagegen fällt auf, was wieder dazukam.
  const seen = useRef<EditBase | null>(null);
  if (baseOf.current !== editor) {
    baseOf.current = editor;
    base.current = heads ? editBase({ blocks: initialBlocks.length ? (editor.document as unknown as BlockJson[]) : [], raw: initialBlocks, heads }) : null;
    seen.current = base.current;
  }

  // Eingespieltes, das auf die Tipp-Pause wartet. `sent`: was der Editor zeigte, als er es sandte (`answer`) oder zu laden begann.
  const waiting = useRef<{ answer: boolean; sent: BlockJson[]; merged: Pick<MergedDocument, 'blocks' | 'heads'> } | null>(null);
  const pause = useRef<ReturnType<typeof setTimeout> | null>(null);
  const typedAt = useRef(-Infinity);
  // Änderungen am Dokument, die keine Eingaben sind.
  const adopting = useRef(false);
  const quietly = (change: () => void) => {
    adopting.current = true;
    try {
      change();
    } finally {
      adopting.current = false;
    }
  };
  // Zählt Speicherungen und Übernahmen: Was davor geladen wurde, ist danach überholt.
  const turn = useRef(0);
  const saving = useRef<Promise<void> | null>(null);

  // Änderungen von außen, die das Backend schon gespeichert hat (`outside`).
  const changes = useRef<(() => void)[]>([]);
  const dragging = useRef((): boolean => false);

  /** Kam alles, was seit `before` anders ist, von eigenen Wahlen? Was der Editor davon zeigt, ist erledigt. */
  const chosen = useRef((_before: BlockJson[]): boolean => false);
  chosen.current = (before) => {
    if (!ownChoices?.current.length) return false;
    const shown = ownChoices.current.flatMap(({ id, block }) => {
      const there = editor.getBlock(id) as unknown as BlockJson | undefined;
      const choice = { id, block: block && asShown(editor, [{ ...block, id, children: [] }], [])[0] };
      return (choice.block ? there && blockKey(there) === blockKey(choice.block) : !there) ? [choice] : [];
    });
    ownChoices.current = ownChoices.current.filter((c) => !shown.some((s) => s.id === c.id));
    return shown.length > 0 && onlyChoices(before, editor.document as unknown as BlockJson[], shown);
  };

  /** Übernimmt, was wartet, sobald es nicht stört, und danach die Änderungen von außen. Sonst versucht es das später wieder. */
  const adopt = useRef(() => {});
  adopt.current = () => {
    if (pause.current) clearTimeout(pause.current);
    pause.current = null;
    // Eine laufende Speicherung bringt den neueren Stand mit und stößt danach wieder an.
    if (saving.current || gone.current || !(waiting.current || changes.current.length)) return;
    const typing = changes.current.length ? 0 : ADOPT_PAUSE_MS - (performance.now() - typedAt.current);
    const wait = isBusy(editor, dragging.current()) ? ADOPT_PAUSE_MS : typing;
    if (wait > 0) {
      pause.current = setTimeout(() => adopt.current(), wait);
      return;
    }
    if (waiting.current && base.current) {
      const { answer, sent, merged } = waiting.current;
      waiting.current = null;
      turn.current++;
      try {
        const live = editor.document as unknown as BlockJson[];
        const blocks = asShown(editor, merged.blocks, live);
        const { steps, kept } = liveMerge(sent, live, blocks, answer ? null : base.current.pairs);
        if (steps.length) quietly(() => holdScroll(editor.domElement, () => applySteps(editor, steps)));
        const own = steps.length > 0 && chosen.current(live);
        base.current = mergedBase(base.current, { blocks, raw: merged.blocks, heads: merged.heads }, kept);
        const over = adoptedOver(seen.current ?? base.current, base.current);
        seen.current = base.current;
        cbs.current.onAdopted?.(steps.length > 0, own ? null : over);
      } catch (e) {
        // Nicht darstellbar: Die Paare bleiben, also überschreibt die nächste Speicherung nichts davon.
        cbs.current.onError?.(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
      }
    }
    if (!changes.current.length) return;
    changes.current.splice(0).forEach((change) => change());
    // Auch speichern, wenn sie schon dastanden: Erst dann stehen sie nicht mehr aus (open_docs.rs).
    dirty.current = true;
    void flush.current(false);
  };
  const outside = useRef((change: () => void) => {
    changes.current.push(change);
    adopt.current();
  });
  useEffect(() => {
    const drag = watchDrag();
    dragging.current = drag.active;
    return drag.stop;
  }, [editor]);

  const given = useRef((_blocks: BlockJson[]): SaveBase | null => null);
  given.current = (blocks) => base.current && saveBase({ ...base.current, meta: titleBase?.current.heads ?? base.current.meta }, blocks);

  const save = useRef(async (_deferred: boolean) => {});
  save.current = async (deferred) => {
    if (!base.current) return;
    const { pairs } = base.current;
    quietly(() =>
      renameDoubles(editor, (b) => {
        const before = pairs.get(b.id)?.before;
        return !!before && blockKey(before) === blockKey(b);
      }),
    );
    dirty.current = false;
    turn.current++;
    const blocks = editor.document as unknown as BlockJson[];
    const from = given.current(blocks)!;
    try {
      const result = await api.saveDocument(documentId, toSend(base.current, blocks), from);
      base.current = savedBase(base.current, blocks, from, result);
      waiting.current = result.merged ? { answer: true, sent: blocks, merged: result.merged } : null;
      if (result.merged) cbs.current.onMerged?.(result.merged);
      if (!dirty.current) markSaved(`doc:${documentId}`);
      // Nichts geändert (z. B. getippt und wieder gelöscht): nichts neu zu laden.
      const changed = result.created.length + result.updated.length + result.deleted.length > 0 || result.structureChanged;
      if (changed) cbs.current.onSaved?.(deferred);
    } catch (e) {
      dirty.current = true;
      markFailed(`doc:${documentId}`);
      if (documentNotFound(e)) cbs.current.onGone?.();
      else reportFailure(`doc:${documentId}`, () => cbs.current.onError?.(t('Speichern fehlgeschlagen: {e}', { e: String(e) })));
    }
  };

  // Eine Speicherung nach der anderen: Erst die Antwort sagt der nächsten, wovon sie ausgeht.
  const again = useRef<{ deferred: boolean } | null>(null);
  const flush = useRef((_deferred = true): Promise<void> => Promise.resolve());
  flush.current = (deferred = true) => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    if (saving.current) {
      again.current = { deferred: deferred && (again.current?.deferred ?? true) };
      return saving.current;
    }
    if (!dirty.current) return Promise.resolve();
    const run = async () => {
      for (let next: { deferred: boolean } | null = { deferred }; next && dirty.current; next = again.current) {
        again.current = null;
        await save.current(next.deferred);
      }
      again.current = null;
      saving.current = null;
      if (gone.current && dirty.current) cbs.current.onLost?.(plainText(editor.document as unknown as BlockJson[]));
      adopt.current();
    };
    const running = run();
    saving.current = running;
    return trackSave(running, documentId);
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
    unsavedRef.current = (sending) => (dirty.current || (sending && saving.current) ? plainText(editor.document as unknown as BlockJson[]) : null);
    return () => {
      unsavedRef.current = null;
    };
  }, [unsavedRef, editor]);

  useEffect(() => {
    if (!onLive) return;
    onLive({
      refresh: async (load) => {
        for (;;) {
          await flush.current();
          if (saving.current) continue; // `adopt` hat gleich die nächste begonnen: Ob sie gelingt, ist offen
          const [seen, sent, clean] = [turn.current, editor.document as unknown as BlockJson[], !dirty.current];
          const doc = await load();
          if (turn.current !== seen) continue; // inzwischen gespeichert oder übernommen
          if (clean) {
            waiting.current = { answer: false, sent, merged: doc };
            adopt.current();
          }
          return { doc, clean: clean && !dirty.current };
        }
      },
    });
    return () => onLive(null);
  }, [onLive, editor]);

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
      editBlock(editor, { ...(block as unknown as BlockJson), content });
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
      outside.current(() => {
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
      outside.current(() => {
        const block = editor.getBlock(blockId) as unknown as BlockJson | undefined;
        if (block && !taskEditApplied(block, edit)) editBlock(editor, { ...block, ...applyTaskEdit(block, edit) });
      });
    });
  }, [api, editor, documentId, editable]);

  // Vor dem Beenden der App bzw. Verstecken des Fensters sofort speichern (lib/pendingSaves).
  useEffect(() => registerFlusher(() => flush.current()), []);

  useEffect(() => {
    const save = () => void flush.current();
    // Läuft noch eine Speicherung, käme die nächste zu spät: gleich mitschicken. Schlimmstenfalls bleibt eine Fassung wählbar.
    const unload = () => {
      const blocks = editor.document as unknown as BlockJson[];
      const from = saving.current && dirty.current && given.current(blocks);
      if (from) api.saveDocument(documentId, toSend(base.current!, blocks), from).catch(() => {});
      save();
    };
    window.addEventListener('beforeunload', unload);
    document.addEventListener('visibilitychange', save);
    if (autoFocus) editor.focus();
    gone.current = false;
    return () => {
      gone.current = true;
      window.removeEventListener('beforeunload', unload);
      if (pause.current) clearTimeout(pause.current);
      document.removeEventListener('visibilitychange', save);
      save(); // beim Verlassen des Dokuments sofort speichern
    };
  }, [api, documentId, editor, autoFocus]);

  const onChange = () => {
    if (!editable || adopting.current) return;
    typedAt.current = performance.now();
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
