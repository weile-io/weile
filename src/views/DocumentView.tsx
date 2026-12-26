import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState } from 'react';
import type { AdoptedOver, BlockJson, WeileApi, DocumentKind, DocumentMeta, HistoryPoint, LoadedDocument, MergedDocument } from '../api/types';
import { AnchorTimePicker } from '../components/AnchorTimePicker';
import { BlockHistory } from '../components/BlockHistory';
import { ConflictButton, useConflicts } from '../components/ConflictDialog';
import { ContextSidebar } from '../components/ContextSidebar';
import { CopyLost, keptText, LostText } from '../components/CopyUnsaved';
import { DecideLine } from '../components/DecideDialog';
import { useEventNotes } from '../components/eventNotes';
import { useForeignHint } from '../components/ForeignHint';
import type { EditBlock } from '../editor/Editor';
import type { LiveEditor } from '../editor/useSaving';
import { HistoryBar } from '../components/HistoryBar';
import { BackIcon, ClockIcon, CloseIcon, NewWindowIcon, PromoteIcon } from '../components/icons';
import { Menu } from '../components/Menu';
import { useReplaced } from '../components/ReplacedNotice';
import { usePurgeQuestion } from '../components/PurgeQuestions';
import { SaveButton } from '../components/SaveButton';
import { hasFiles } from '../lib/attachments';
import { docLinkStore } from '../editor/docLinkStore';
import { changedBlockIds, withRemovedBlocks } from '../lib/blocks';
import { overtaken, type OwnChoice } from '../lib/conflicts';
import { documentNotFound, objectTitle } from '../lib/questions';
import { formatLong, localTimeZone } from '../lib/time';
import { t } from '../i18n';
import { keepCaret } from '../lib/keepCaret';
import { ADOPT_PAUSE_MS, isPending, keepLost, markFailed, markPending, markSaved, othersSaved, registerDraft, registerFlusher, registerUnsaved, reportFailure, trackSave, whenSaved } from '../lib/pendingSaves';

// BlockNote ist groß und braucht ein echtes DOM: getrennt laden (auch für Tests austauschbar).
const Editor = lazy(() => import('../editor/Editor').then((m) => ({ default: m.Editor })));
const CanvasEditor = lazy(() => import('../editor/CanvasEditor').then((m) => ({ default: m.CanvasEditor })));

export const TITLE_SAVE_DELAY_MS = 500;
/**
 * Nach dem Speichern beim Tippen: so lange Ruhe, bevor Kopf (Tags) und Kontext-Seitenleiste neu
 * geladen werden. Das Nachladen kostet mehrere Abfragen und Neuaufbau; mitten im Schreiben stört es.
 */
export const CONTEXT_REFRESH_DELAY_MS = 1500;

interface Props {
  api: WeileApi;
  id: string;
  now: () => number;
  theme: 'light' | 'dark';
  autoFocus?: boolean;
  /** Block, zu dem beim Öffnen gesprungen wird (z. B. eine Aufgabe aus der Aufgabenliste). */
  focusBlock?: string;
  onOpen: (id: string) => void;
  onOpenPerson: (id: string) => void;
  /** Nach dem Verschieben in den Papierkorb (App geht zur Timeline und bietet „Rückgängig“). */
  onTrashed: (meta: DocumentMeta) => void;
  /** Hier aus dem Papierkorb geholt. */
  onRestored?: () => void;
  onError: (message: string, here?: boolean) => void;
  /** Dokument aus der Kontext-Seitenleiste neben diesem öffnen. */
  onOpenSide?: (id: string) => void;
  /** Diese Notiz in einem eigenen Fenster öffnen (nur Desktop). */
  onOpenWindow?: (id: string) => void;
  /** „Zurück“ in der Werkzeugleiste (vorige Ansicht). */
  onBack?: () => void;
  /** „Schließen“ in der Werkzeugleiste (Hauptfenster: zur Timeline; Notizfenster: Fenster zu). */
  onClose?: () => void;
  /** Die Notiz hat schon ihr eigenes Fenster (`DocWindow`); dort sind nicht alle Befehle erlaubt. */
  inNoteWindow?: boolean;
  /** Ohne Kontext-Seitenleiste (Hauptdokument, während daneben ein zweites offen ist). */
  hideSidebar?: boolean;
  /** Zweites Dokument daneben: eigene Kopfzeile statt „Löschen“, keine Seitenleiste. */
  side?: { onClose: () => void; onSwap: () => void; onPromote: () => void };
  /** Meldet die Art des Dokuments (Notiz/Thema), sobald sie bekannt ist oder sich ändert. */
  onKind?: (kind: DocumentKind) => void;
  /** Großen Graphen öffnen (Knoten hervorgehoben). */
  onOpenGraph?: (focus: string) => void;
  /** Über der Ansicht liegt ein Dialog: Darunter ist nichts zu bedienen. */
  onCover?: (covered: boolean) => void;
  /** Meldet, ob sie endgültig gelöscht ist. */
  onMissing?: (missing: boolean) => void;
}

interface PastState {
  at: number;
  blocks: BlockJson[];
  changed: string[];
  /** In diesem Schritt entfernte Blöcke; stehen durchgestrichen an ihrer alten Stelle in `blocks`. */
  removed: string[];
}

/** „KI“, wenn ein Agent das Dokument angelegt oder geändert hat (Einzelheiten im Tooltip). */
export function AgentMark({ meta }: { meta: Pick<DocumentMeta, 'agentCreated' | 'agentChangedAt' | 'createdAt'> }) {
  if (!meta.agentCreated && !meta.agentChangedAt) return null;
  const changed = meta.agentChangedAt ? t('Zuletzt von einem KI-Agenten geändert: {when}', { when: formatLong(meta.agentChangedAt) }) : '';
  // Beim Anlegen setzt der Agent auch den Inhalt; als Änderung zählt erst, was später kam.
  const laterChange = !!meta.agentChangedAt && meta.agentChangedAt - meta.createdAt > 60_000;
  const text = meta.agentCreated
    ? [t('Von einem KI-Agenten angelegt.'), laterChange ? changed : ''].filter(Boolean).join(' ')
    : changed;
  return (
    <span className="wl-agentmark" title={text}>
      <span aria-hidden="true">{t('KI')}</span>
      <span className="wl-visually-hidden">{text}</span>
    </span>
  );
}

/** Dokumentansicht: Zeitstempel, Titel, Tags, Editor bzw. Historie, Kontext-Seitenleiste. */
export function DocumentView({ api, id, now, theme, autoFocus, focusBlock, onOpen, onOpenPerson, onTrashed, onRestored, onError, onOpenSide, onOpenWindow, inNoteWindow = false, onBack, onClose, hideSidebar, side, onKind, onOpenGraph, onCover, onMissing }: Props) {
  const titleId = useId();
  const [doc, setDoc] = useState<LoadedDocument | null>(null);
  // Endgültig gelöscht (z. B. per „Zurück“ erreicht): eigener Hinweis statt Ladefehler.
  const [missing, setMissing] = useState(false);
  useEffect(() => onMissing?.(missing), [missing, onMissing]);
  const [meta, setMeta] = useState<DocumentMeta | null>(null);
  const [title, setTitle] = useState('');
  const [picking, setPicking] = useState(false);
  const [refreshKey, setRefreshKey] = useState(0);
  const [editorKey, setEditorKey] = useState(0);
  const [points, setPoints] = useState<HistoryPoint[] | null>(null); // null = Historie zu
  const [index, setIndex] = useState(0);
  const [past, setPast] = useState<PastState | null>(null);
  const [restoring, setRestoring] = useState(false);
  // Historie pro Block: offener Block und der Block, zu dem nach dem Wiederherstellen gesprungen wird.
  const [blockHistory, setBlockHistory] = useState<string | null>(null);
  const [jumpTo, setJumpTo] = useState<string | undefined>(undefined);
  const titleTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingTitle = useRef<string | null>(null);
  const flushRef = useRef<(() => Promise<void>) | null>(null);
  const filesRef = useRef<((files: File[]) => Promise<void>) | null>(null);
  const editRef = useRef<EditBlock | null>(null);
  const editBlock = useCallback<EditBlock>((blockId, transform) => editRef.current?.(blockId, transform) ?? Promise.resolve(false), []);

  // Anderswo wurde hier etwas geändert: Hinweis, sobald es zu sehen ist.
  const foreign = useRef(false);
  const [hint, putHint] = useForeignHint(api, 'document', id);
  const showHint = useCallback((over: AdoptedOver) => {
    if (!foreign.current) return;
    foreign.current = false;
    putHint(over);
  }, [putHint]);
  const unsavedRef = useRef<((sending?: boolean) => string | null) | null>(null);
  const titleRef = useRef('');
  titleRef.current = title;
  // Titel und Marke sind ein Paar, das nur zusammen ersetzt wird. Dieselbe Marke nennt der Editor beim Speichern.
  const titleBase = useRef({ before: '', heads: '' });
  const titleSaving = useRef<Promise<void> | null>(null);
  const titleSent = useRef(false);
  // Hier gewählte Fassungen: Dass sie erscheinen, ist keine Änderung von anderswo.
  const ownBlocks = useRef<OwnChoice[]>([]);
  const ownTitle = useRef<{ text: string | null; valid: boolean } | null>(null);
  const titleField = useRef<HTMLInputElement>(null);
  const titleTyped = useRef({ at: -Infinity, composing: false });
  /** Ein Titel von anderswo, der auf die Tipp-Pause wartet. */
  const titleLater = useRef<{ timer: ReturnType<typeof setTimeout>; adopt: () => void } | null>(null);
  const dropLater = () => {
    clearTimeout(titleLater.current?.timer);
    titleLater.current = null;
  };
  /**
   * Die Marke davor, wenn danach ein anderer Titel zu sehen ist. Steht der Cursor darin, erscheint er wie bei den Feldern
   * einer Person erst nach der Tipp-Pause; bis dahin geht, was hier getippt wird, vom alten aus.
   */
  const adoptTitle = useCallback((next: string, heads: string): AdoptedOver | null => {
    dropLater();
    if (pendingTitle.current !== null || titleSaving.current) return null; // wird hier bearbeitet: `flushTitle` übernimmt danach
    const focused = document.activeElement !== null && document.activeElement === titleField.current;
    const { at, composing } = titleTyped.current;
    const rest = composing ? ADOPT_PAUSE_MS : ADOPT_PAUSE_MS - (performance.now() - at);
    if (focused && rest > 0 && next !== titleField.current!.value) {
      const adopt = () => {
        const over = adoptTitle(next, heads);
        if (!over) return;
        foreign.current = true; // die Blöcke können den Hinweis schon verbraucht haben
        showHint(over);
      };
      titleLater.current = { timer: setTimeout(adopt, rest), adopt };
      return null;
    }
    const [{ before, heads: over }, shown] = [titleBase.current, titleRef.current];
    titleBase.current = { before: next, heads };
    if (focused) keepCaret(() => setTitle(next));
    else setTitle(next);
    const own = ownTitle.current?.text === next;
    if (own) ownTitle.current = null;
    return next !== shown && next !== before && !own ? { meta: over, blocks: {} } : null;
  }, [showHint]);

  // Wo zwischen Fassungen zu wählen ist. Solange etwas ankam, das der Editor noch nicht übernommen hat, kann die nächste
  // Speicherung daraus einen Konflikt machen (`behind`). Sonst fragt das Speichern nicht nach. Gezählt wird, was ankam,
  // was davon im zuletzt geladenen Stand steckt und was der Editor zeigt.
  const news = useRef({ arrived: 0, loaded: 0, shown: 0 });
  const merging = useRef(false); // die Antwort einer Speicherung wartet noch auf den Editor
  const behind = () => news.current.shown < news.current.arrived;
  const flushTitleRef = useRef((): Promise<void> => Promise.resolve());
  const deciding = {
    api,
    id,
    save: async () => {
      await flushRef.current?.();
      await flushTitleRef.current();
      return !isPending(`doc:${id}`, `title:${id}`);
    },
    gone: missing,
    onError,
    onCover,
    focusBack: (target: string | null) => pane.current?.querySelector<HTMLElement>(target === 'title' ? '.wl-title' : '.bn-editor, .wl-canvas')?.focus({ preventScroll: true }),
  };
  const question = usePurgeQuestion({ ...deciding, kind: 'document', inNoteWindow });
  const conflicts = useConflicts({
    ...deciding,
    readOnly: !doc || doc.deletedAt !== null || points !== null,
    onOwn: ({ conflict: { objectKind, target } }, side) => {
      if (objectKind === 'document') return void (ownTitle.current = side && { text: side.text, valid: false });
      ownBlocks.current = ownBlocks.current.filter((c) => c.id !== target);
      if (side) ownBlocks.current.push({ id: target, block: side.block });
    },
    onChosen: ({ conflict: { objectKind, target } }) => {
      const own = objectKind === 'document' ? ownTitle.current : ownBlocks.current.find((c) => c.id === target);
      if (own) own.valid = true;
    },
  });
  const openHistoryRef = useRef((_: string) => {});
  const [replaced, lookReplaced] = useReplaced(api, id, useCallback((blockId: string) => openHistoryRef.current(blockId), []));
  const { load: loadOpen, any: anyConflicts } = conflicts;
  const loadConflicts = useCallback(() => {
    loadOpen();
    lookReplaced();
  }, [loadOpen, lookReplaced]);
  const eventNotes = useEventNotes(api, id, doc);
  const pane = useRef<HTMLElement>(null);

  /** Der einzige Weg, einen Stand zu laden, den der Editor danach zeigt. */
  const load = useCallback(async () => {
    const { arrived } = news.current;
    const [blocks, titled] = [ownBlocks.current.filter((c) => c.valid), ownTitle.current?.valid ? ownTitle.current : null];
    const d = await api.getDocument(id, { forEditor: true });
    news.current.loaded = arrived;
    // Inzwischen steht dort Neueres: Die Wahl erscheint nicht mehr und darf später nichts verschweigen.
    const late = overtaken(blocks, d.blocks);
    ownBlocks.current = ownBlocks.current.filter((c) => !late.includes(c));
    if (titled && titled === ownTitle.current && titled.text !== d.title) ownTitle.current = null;
    return d;
  }, [api, id]);
  /** Diesen Stand zeigen; baut den Editor neu auf, wenn sich `editorKey` oder der Papierkorb ändert. */
  const show = useCallback((d: LoadedDocument) => {
    setDoc(d);
    setMeta(d);
    adoptTitle(d.title, d.heads.meta);
    news.current.shown = news.current.loaded;
    loadConflicts();
  }, [adoptTitle, loadConflicts]);

  useEffect(() => {
    let alive = true;
    setDoc(null);
    setMissing(false);
    foreign.current = false;
    // Vor dem Laden anmelden: Solange der Editor offen ist, ändern KI-Agenten das Dokument nicht
    // (sonst überschriebe der Editor ihre Änderung beim nächsten Speichern).
    const opened = api.documentOpened(id).catch(() => {});
    opened
      .then(() => whenSaved(id)) // auch, was die eben verlassene Ansicht derselben Notiz noch schreibt
      .then(load)
      .then((d) => {
        if (alive) show(d);
      })
      .catch((e) => {
        if (!alive) return;
        if (documentNotFound(e)) setMissing(true);
        else onError(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
      });
    // Was die eben verlassene Notiz noch schreibt, kann hierher verweisen: Danach lädt der Rand einmal neu.
    void othersSaved(id).then((any) => {
      if (any && alive) setRefreshKey((k) => k + 1);
    });
    return () => {
      alive = false;
      // Erst abmelden, wenn das Speichern beim Schließen des Editors durch ist.
      void opened
        .then(() => whenSaved(id))
        .then(() => api.documentClosed(id))
        .catch(() => {});
    };
  }, [api, id, onError, load, show]);

  const gone = useRef(false);
  /** Das Speichern ergab: Sie ist endgültig gelöscht. Ist die Ansicht noch da, zeigt sie es selbst. */
  const onGone = useCallback(() => {
    if (!gone.current) return setMissing(true);
    onError(`${t('„{title}“ wurde inzwischen endgültig gelöscht.', { title: objectTitle(titleRef.current, 'document') })} ${keptText(inNoteWindow)}`);
  }, [onError, inNoteWindow]);
  const flushTitle = useCallback((): Promise<void> => {
    if (titleTimer.current) clearTimeout(titleTimer.current);
    titleTimer.current = null;
    // Nacheinander, wie im Editor: Erst die Antwort bringt das neue Paar.
    if (titleSaving.current) return trackSave(titleSaving.current.then(flushTitle), id);
    const next = pendingTitle.current;
    pendingTitle.current = null;
    if (next === null) return Promise.resolve();
    titleSent.current = true;
    const saving = api
      .setTitle(id, next, titleBase.current)
      .finally(() => (titleSent.current = false))
      .then((m) => {
        titleSaving.current = null;
        docLinkStore.remember([m]);
        setMeta(m);
        // Im Papierkorb drüben und hier nichts geändert: Marke behalten, sonst gölte die nächste Eingabe als dorthin gewollt.
        if (m.deletedAt === null) {
          if (pendingTitle.current === null) adoptTitle(m.title, m.heads);
          else titleBase.current = { before: m.title, heads: m.heads };
        }
        if (pendingTitle.current === null) markSaved(`title:${id}`);
        if (behind() || anyConflicts()) loadConflicts();
      })
      .catch((e) => {
        titleSaving.current = null;
        // Bleibt offen, bis es gelingt; ist die Ansicht schon zu, steht er nur noch hier.
        if (gone.current) {
          keepLost({ title: next, text: '' }, id);
          markSaved(`title:${id}`); // zu speichern ist hier nichts mehr
        } else {
          pendingTitle.current ??= next;
          markFailed(`title:${id}`);
        }
        if (documentNotFound(e)) onGone();
        else reportFailure(`title:${id}`, () => onError(t('Titel nicht gespeichert: {e}', { e: String(e) })));
      });
    titleSaving.current = saving;
    return trackSave(saving, id);
  }, [api, id, onError, onGone, adoptTitle, loadConflicts, anyConflicts]);
  flushTitleRef.current = flushTitle;

  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      dropLater();
      void flushTitle();
    };
  }, [flushTitle]);
  useEffect(() => registerFlusher(flushTitle), [flushTitle]);
  const missingRef = useRef(missing);
  missingRef.current = missing;
  const dropTitle = useCallback(() => {
    pendingTitle.current = null;
    markSaved(`title:${id}`);
  }, [id]);
  // Endgültig gelöscht: Auch der Titel ist nicht mehr zu speichern, nur noch zu kopieren. Erst nach dem Text, der ihn mitnimmt.
  useEffect(() => {
    if (!missing) return;
    void whenSaved(id).then(() => {
      if (pendingTitle.current === null) return;
      keepLost({ title: pendingTitle.current, text: '' }, id);
      dropTitle();
    });
  }, [missing, id, dropTitle]);
  useEffect(
    () =>
      registerUnsaved(() => {
        const text = unsavedRef.current?.() ?? null;
        return text === null && pendingTitle.current === null ? null : { title: titleRef.current, text: text ?? '' };
      }),
    [],
  );
  // Was gerade geschrieben wird, zählt beim Beenden auch: Vielleicht antwortet das Speichern nie.
  useEffect(
    () =>
      registerDraft(() => {
        if (pendingTitle.current !== null || unsavedRef.current?.() != null) return null; // steht schon in `unsavedTexts`
        const text = unsavedRef.current?.(true) ?? null;
        return text === null && !titleSent.current ? null : { title: titleRef.current, text: text ?? '' };
      }),
    [],
  );

  // Eingespieltes vom anderen Gerät übernimmt der Editor (`LiveEditor`). Ist er gerade nicht da oder die Historie offen,
  // wird es nur vermerkt und danach nachgeholt.
  const live = useRef<LiveEditor | null>(null);
  const stale = useRef(false);
  const historyOpen = points !== null;
  const historyRef = useRef(historyOpen);
  historyRef.current = historyOpen;
  const docRef = useRef(doc);
  docRef.current = doc;
  const looking = useRef(false);
  const look = useCallback(async () => {
    stale.current = true;
    if (looking.current) return;
    looking.current = true;
    try {
      while (stale.current && live.current && !gone.current) {
        stale.current = false;
        await whenSaved(id); // auch, was ein eben geschlossener Editor noch schreibt
        await flushTitle();
        const editor: LiveEditor | null = live.current;
        if (!editor) {
          stale.current = true;
          break;
        }
        const late = behind();
        const { doc: d, clean } = await editor.refresh(load);
        if (gone.current) break;
        if (late) loadConflicts();
        if (live.current !== editor) {
          stale.current = true;
          continue;
        }
        if ((d.deletedAt !== null) !== (docRef.current?.deletedAt != null)) {
          // Steht hier noch Ungespeichertes, bleibt die Notiz offen: Es holt sie beim Speichern aus dem Papierkorb.
          if (clean && pendingTitle.current === null) show(d);
        } else {
          setMeta(d);
          const over = adoptTitle(d.title, d.heads.meta);
          if (over) {
            foreign.current = true; // die Blöcke können den Hinweis schon verbraucht haben
            showHint(over);
          }
        }
      }
    } catch (e) {
      if (gone.current) return;
      if (documentNotFound(e)) setMissing(true);
      else stale.current = true; // beim nächsten Anlass noch einmal
    } finally {
      looking.current = false;
    }
  }, [adoptTitle, flushTitle, load, loadConflicts, show, showHint]);
  const onLive = useCallback(
    (editor: LiveEditor | null) => {
      live.current = editor;
      // Was er beim Schließen noch speichert, kennt der nächste nicht.
      if (!editor) stale.current ||= isPending(`doc:${id}`);
      else if (stale.current) void look();
    },
    [id, look],
  );
  // Das Ereignis nennt auch Unverändertes. Was dieses Fenster selbst speichert, meldet es nicht.
  useEffect(
    () =>
      api.onDocumentsChanged((changed) => {
        if (changed && changed !== id) return;
        foreign.current = true;
        news.current.arrived++;
        if (historyRef.current) stale.current = true;
        else void look();
      }),
    [api, id, look],
  );
  /** Holt Vermerktes nach, auch wenn das Laden zuvor scheiterte. */
  const catchUp = useCallback(() => {
    if (stale.current && live.current && !historyRef.current) void look();
  }, [look]);
  useEffect(() => {
    if (!historyOpen) catchUp();
  }, [historyOpen, catchUp]);
  useEffect(() => {
    window.addEventListener('focus', catchUp);
    return () => window.removeEventListener('focus', catchUp);
  }, [catchUp]);

  const refreshTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const refreshAfterSave = useCallback(() => {
    if (refreshTimer.current) clearTimeout(refreshTimer.current);
    refreshTimer.current = null;
    api.getDocument(id).then(setMeta, () => {});
    setRefreshKey((k) => k + 1);
  }, [api, id]);
  const onSaved = useCallback(
    (deferred?: boolean) => {
      catchUp();
      if (behind() || anyConflicts()) loadConflicts();
      // Kam nichts Fremdes zurück, ging die Speicherung vom geladenen Stand aus.
      if (!merging.current) news.current.shown = news.current.loaded;
      if (!deferred) return refreshAfterSave();
      if (refreshTimer.current) clearTimeout(refreshTimer.current);
      refreshTimer.current = setTimeout(refreshAfterSave, CONTEXT_REFRESH_DELAY_MS);
    },
    [refreshAfterSave, catchUp, loadConflicts, anyConflicts],
  );
  const onAdopted = useCallback(
    (changed: boolean, over: AdoptedOver | null) => {
      merging.current = false;
      news.current.shown = news.current.loaded;
      if (!changed) return void (foreign.current = false); // nur das eigene Speichern
      if (over) showHint(over);
      else foreign.current = false; // nur die eigene Wahl
      refreshAfterSave();
    },
    [showHint, refreshAfterSave],
  );
  const onMerged = useCallback(
    (m: MergedDocument) => {
      merging.current = true;
      const over = adoptTitle(m.title, m.heads.meta);
      if (over) showHint(over);
    },
    [adoptTitle, showHint],
  );
  useEffect(
    () => () => {
      if (refreshTimer.current) clearTimeout(refreshTimer.current);
    },
    [refreshAfterSave],
  );

  // Stand zum gewählten Historienpunkt laden (letzter Punkt = aktueller, bearbeitbarer Stand).
  useEffect(() => {
    if (!points || index >= points.length - 1) {
      setPast(null);
      return;
    }
    let alive = true;
    const at = points[index].at;
    Promise.all([api.documentAt(id, at), index > 0 ? api.documentAt(id, points[index - 1].at) : Promise.resolve([])])
      .then(([blocks, before]) => {
        if (!alive) return;
        const merged = withRemovedBlocks(before, blocks);
        setPast({ at, blocks: merged.blocks, changed: changedBlockIds(before, blocks), removed: merged.removed });
      })
      .catch((e) => onError(t('Stand konnte nicht geladen werden: {e}', { e: String(e) })));
    return () => {
      alive = false;
    };
  }, [api, id, points, index, onError]);

  const kind = meta?.kind;
  useEffect(() => {
    if (kind) onKind?.(kind);
  }, [kind, onKind]);

  const Pane = side ? 'section' : 'main';
  const paneLabel = side ? t('Zweites Dokument') : undefined;
  if (missing)
    return (
      <div className={side ? 'wl-docwrap wl-docwrap--side' : 'wl-docwrap'}>
        <Pane className="wl-doc" aria-label={paneLabel}>
          <div className="wl-doc__toolbar" role="toolbar" aria-label={t('Notiz')}>
            {onBack && !side && (
              <button type="button" className="wl-btn wl-btn--quiet wl-tool" title={t('Zurück zur vorigen Ansicht (Strg/⌘ + [)')} onClick={onBack}>
                <BackIcon />
                <span>{t('Zurück')}</span>
              </button>
            )}
            <span className="wl-spacer" />
            {(side?.onClose ?? onClose) && (
              <button type="button" className="wl-btn wl-btn--quiet wl-tool" title={t('Schließen')} onClick={side?.onClose ?? onClose}>
                <CloseIcon />
                <span>{t('Schließen')}</span>
              </button>
            )}
          </div>
          <div className="wl-notice" role="status">
            <span>{t('Dieses Dokument wurde endgültig gelöscht und lässt sich nicht mehr öffnen.')}</span>
            <CopyLost id={id} />
          </div>
        </Pane>
      </div>
    );
  if (!doc || !meta)
    return (
      <div className={side ? 'wl-docwrap wl-docwrap--side' : 'wl-docwrap'}>
        <Pane className="wl-doc" aria-label={paneLabel} aria-busy="true" />
      </div>
    );

  const changeKind = (kind: DocumentKind) => {
    api
      .setKind(id, kind)
      .then((m) => {
        docLinkStore.remember([m]);
        setMeta(m);
        setPicking(false);
        setRefreshKey((k) => k + 1);
      })
      .catch((e) => onError(t('Nicht umgewandelt: {e}', { e: String(e) })));
  };

  const applyAnchor = (ms: number) => {
    setPicking(false);
    api
      .setAnchor(id, ms, localTimeZone())
      .then((m) => {
        docLinkStore.remember([m]);
        setMeta(m);
      })
      .catch((e) => onError(t('Ankerzeit nicht gespeichert: {e}', { e: String(e) })));
  };

  /** Zurück zum bearbeitbaren Stand: Der Editor wird neu aufgebaut und braucht den Stand von jetzt. */
  const backToLive = async (then: () => void) => {
    if (!past) return then(); // er steht noch da
    try {
      await whenSaved(id);
      stale.current = false; // was ab hier kommt, wird nach dem Aufbau nachgeholt
      show(await load());
      then();
    } catch (e) {
      if (documentNotFound(e)) setMissing(true);
      else onError(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
    }
  };

  const toggleHistory = async () => {
    if (points) return backToLive(() => setPoints(null));
    try {
      await flushRef.current?.();
      const p = await api.history(id);
      setPoints(p);
      setIndex(Math.max(0, p.length - 1));
    } catch (e) {
      onError(t('Historie konnte nicht geladen werden: {e}', { e: String(e) }));
    }
  };

  // Vor dem Wechsel vom bearbeitbaren Stand in die Vergangenheit speichern: Er ist dann der letzte Punkt.
  const changeIndex = async (i: number) => {
    if (points && index === points.length - 1 && i < index) {
      try {
        await flushRef.current?.();
        setPoints(await api.history(id));
      } catch (e) {
        onError(t('Historie konnte nicht geladen werden: {e}', { e: String(e) }));
        return;
      }
    } else if (points && i >= points.length - 1) return backToLive(() => setIndex(i));
    setIndex(i);
  };

  const restore = async () => {
    if (!past || !points || points[index]?.at !== past.at) return; // Stand noch nicht geladen
    if (meta.deletedAt !== null) return; // im Papierkorb schreibgeschützt
    setRestoring(true);
    try {
      await api.restoreVersion(id, past.at);
      show(await load());
      setPast(null);
      setPoints(null);
      setEditorKey((k) => k + 1);
      setRefreshKey((k) => k + 1);
    } catch (e) {
      onError(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) }));
    } finally {
      setRestoring(false);
    }
  };

  const moveToTrash = async () => {
    try {
      await flushRef.current?.();
      await flushTitle();
      // Was noch zu speichern ist, holte die Notiz danach wieder heraus.
      if (isPending(`doc:${id}`, `title:${id}`)) return onError(t('Nicht in den Papierkorb gelegt: Deine letzte Eingabe ließ sich nicht speichern.'));
      onTrashed(await api.trash(id));
    } catch (e) {
      onError(t('Verschieben in den Papierkorb fehlgeschlagen: {e}', { e: String(e) }));
    }
  };

  const restoreFromTrash = () =>
    api.restore(id).then(load).then(
      (d) => {
        onRestored?.();
        show(d);
        setRefreshKey((k) => k + 1);
      },
      (e) => onError(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) })),
    );

  const openBlockHistory = async (blockId: string) => {
    await flushRef.current?.(); // die letzte Fassung soll dem Editor entsprechen
    setBlockHistory(blockId);
  };

  openHistoryRef.current = (blockId) => void openBlockHistory(blockId);

  // Fehler wirft BlockHistory selbst an, damit er im Dialog steht.
  const restoreBlock = async (versionId: number) => {
    const blockId = blockHistory;
    await flushRef.current?.();
    await api.restoreBlock(id, versionId);
    show(await load());
    setBlockHistory(null);
    setJumpTo(blockId ?? undefined);
    setEditorKey((k) => k + 1);
    setRefreshKey((k) => k + 1);
  };

  const conflictBlocks = conflicts.views.filter((v) => v.conflict.objectKind === 'block').map((v) => v.conflict.target);

  // Aus demselben Laden wie die Blöcke: Der Wechsel baut den Editor neu auf.
  const trashed = doc.deletedAt !== null;
  const otherZone = meta.anchorTz !== localTimeZone();
  // Bis der Stand zum gewählten Punkt geladen ist, bleibt der vorige stehen: Dazwischen darf der bearbeitbare Editor nicht
  // mit einem alten Stand aufgebaut werden.
  const shown = past && points && index < points.length - 1 ? past : null;
  const isCanvas = meta.kind === 'canvas';
  const Content = isCanvas ? CanvasEditor : Editor;

  return (
    <div className={side ? 'wl-docwrap wl-docwrap--side' : 'wl-docwrap'}>
      <Pane
        ref={pane as React.RefObject<HTMLDivElement>}
        className={isCanvas ? 'wl-doc wl-doc--canvas' : 'wl-doc'}
        aria-label={paneLabel}
        onDragOver={(e: React.DragEvent) => {
          if (!trashed && hasFiles(e)) e.preventDefault();
        }}
        onDrop={(e: React.DragEvent) => {
          // Im Text fängt BlockNote den Drop selbst ab; daneben (Rand, unter dem Text) ans Ende.
          if (e.defaultPrevented || trashed || shown || !hasFiles(e)) return;
          e.preventDefault();
          void filesRef.current?.(Array.from(e.dataTransfer.files));
        }}
      >
        <div className="wl-doc__toolbar" role="toolbar" aria-label={t('Notiz')}>
          {onBack && !side && (
            <button type="button" className="wl-btn wl-btn--quiet wl-tool" title={t('Zurück zur vorigen Ansicht (Strg/⌘ + [)')} onClick={onBack}>
              <BackIcon />
              <span>{t('Zurück')}</span>
            </button>
          )}
          <DecideLine conflicts={conflicts.views.length} onConflicts={conflicts.open} question={question.asked} onQuestion={question.open} eventNotes={eventNotes} onOpen={onOpen} />
          {!trashed && <SaveButton />}
          <button
            type="button"
            className="wl-btn wl-btn--quiet wl-tool"
            aria-pressed={points !== null}
            title={t('Frühere Stände ansehen und wiederherstellen')}
            onClick={() => void toggleHistory()}
          >
            <ClockIcon />
            <span>{t('Historie')}</span>
          </button>
          {onOpenWindow && !inNoteWindow && !side && (
            <button
              type="button"
              className="wl-btn wl-btn--quiet wl-btn--icon"
              title={t('In neuem Fenster öffnen')}
              aria-label={t('In neuem Fenster öffnen')}
              onClick={() => onOpenWindow(id)}
            >
              <NewWindowIcon />
            </button>
          )}
          {!trashed && !side && (
            <Menu
              label={t('Weitere Aktionen für dieses Dokument')}
              items={[
                ...(onOpenWindow && !inNoteWindow ? [{ label: t('In neuem Fenster öffnen'), run: () => onOpenWindow(id) }] : []),
                ...(meta.kind === 'topic' ? [{ label: t('In Notiz umwandeln (mit Zeitpunkt)'), run: () => changeKind('note') }] : []),
                ...(meta.kind === 'note' ? [{ label: t('In Thema umwandeln (ohne Zeitpunkt)'), run: () => changeKind('topic') }] : []),
                { label: t('In den Papierkorb'), danger: true, run: () => void moveToTrash() },
              ]}
            />
          )}
          {side && (
            <span className="wl-doc__pane">
              <button type="button" className="wl-btn wl-btn--quiet" title={t('Seiten tauschen')} aria-label={t('Seiten tauschen')} onClick={side.onSwap}>
                ⇄
              </button>
              <button type="button" className="wl-btn wl-btn--quiet" title={t('Allein öffnen (mit Kontext)')} onClick={side.onPromote}>
                <span>{t('Allein öffnen')}</span>
                <PromoteIcon />
              </button>
              <button type="button" className="wl-btn wl-btn--quiet wl-btn--icon" aria-label={t('Zweites Dokument schließen')} title={t('Schließen')} onClick={side.onClose}>
                <CloseIcon />
              </button>
            </span>
          )}
          {onClose && !side && (
            <button type="button" className="wl-btn wl-btn--quiet wl-tool" title={t('Notiz schließen')} onClick={onClose}>
              <CloseIcon />
              <span>{t('Schließen')}</span>
            </button>
          )}
        </div>
        {hint}
        <LostText key={id} id={id} inNoteWindow={inNoteWindow} />
        <div className="wl-doc__head">
          {meta.kind === 'topic' ? (
            <span className="wl-kind" title={t('Ein Thema hat keinen Zeitpunkt und steht nicht in der Timeline. Notizen verweisen mit @ darauf.')}>
              {t('Thema')}
            </span>
          ) : (
            <button
              type="button"
              className="wl-anchor"
              aria-expanded={picking}
              title={t('Ankerzeit ändern')}
              onClick={() => setPicking((p) => !p)}
            >
              {formatLong(meta.anchorAt)}
              {otherZone && <span className="wl-anchor__tz"> ({meta.anchorTz})</span>}
            </button>
          )}
          {isCanvas && (
            <span className="wl-kind" title={t('Karten und Pfeile statt Text. Steht mit seinem Zeitpunkt in der Timeline.')}>
              {t('Canvas')}
            </span>
          )}
          <AgentMark meta={meta} />
        </div>
        {trashed && (
          <div className="wl-notice" role="status">
            <span>{t('Dieses Dokument liegt im Papierkorb und ist schreibgeschützt.')}</span>
            <button type="button" className="wl-btn" onClick={() => void restoreFromTrash()}>
              {t('Wiederherstellen')}
            </button>
          </div>
        )}
        {picking && meta.kind !== 'topic' && (
          <AnchorTimePicker value={meta.anchorAt} now={now} onApply={applyAnchor} onCancel={() => setPicking(false)} />
        )}
        <label htmlFor={titleId} className="wl-visually-hidden">
          {t('Titel')}
        </label>
        <div className="wl-titleline">
          <input
            ref={titleField}
            id={titleId}
            className="wl-title"
            placeholder={meta.kind === 'topic' ? t('Name des Themas') : t('Titel (optional)')}
            value={title}
            readOnly={trashed}
            onChange={(e) => {
              setTitle(e.target.value);
              dropLater();
              titleTyped.current.at = performance.now();
              pendingTitle.current = e.target.value;
              markPending(`title:${id}`);
              if (titleTimer.current) clearTimeout(titleTimer.current);
              titleTimer.current = setTimeout(flushTitle, TITLE_SAVE_DELAY_MS);
            }}
            onCompositionStart={() => (titleTyped.current.composing = true)}
            onCompositionEnd={() => (titleTyped.current = { at: performance.now(), composing: false })}
            onBlur={() => {
              void flushTitle();
              setTimeout(() => titleLater.current?.adopt());
            }}
          />
          {conflicts.views.some((v) => v.conflict.objectKind === 'document') && <ConflictButton field={t('Titel')} onOpen={() => conflicts.open('title')} />}
        </div>
        {meta.tags.length > 0 && (
          <div className="wl-doc__tags">
            {meta.tags.map((t) => (
              <span key={t} className="wl-tag">
                #{t}
              </span>
            ))}
          </div>
        )}
        {points && (
          <HistoryBar
            points={points}
            index={index}
            onChange={(i) => void changeIndex(i)}
            onRestore={() => void restore()}
            restoring={restoring}
            readOnly={trashed}
            counts={shown ? { changed: shown.changed.length, removed: shown.removed.length } : undefined}
          />
        )}
        <Suspense fallback={<div className="wl-hint">{t('Editor wird geladen …')}</div>}>
          {shown ? (
            <Content
              key={`past-${shown.at}`}
              api={api}
              documentId={id}
              anchorAt={meta.anchorAt}
              initialBlocks={shown.blocks}
              theme={theme}
              editable={false}
              highlight={shown.changed}
              removed={shown.removed}
            />
          ) : (
            <Content
              key={`live-${editorKey}-${trashed}`}
              editable={!trashed}
              api={api}
              documentId={id}
              anchorAt={meta.anchorAt}
              initialBlocks={doc.blocks}
              heads={doc.heads}
              titleBase={titleBase}
              theme={theme}
              autoFocus={autoFocus && editorKey === 0}
              focusBlockId={editorKey === 0 ? focusBlock : jumpTo}
              onSaved={onSaved}
              onError={onError}
              onMerged={onMerged}
              onAdopted={onAdopted}
              onLive={onLive}
              onGone={onGone}
              onLost={(text) => {
                if (missingRef.current) dropTitle(); // er steht über dem Text
                keepLost({ title: titleRef.current, text }, id);
                // Zu speichern ist davon nichts mehr; der nächste Editor derselben Notiz hat vielleicht schon Neues.
                if (unsavedRef.current?.() == null) markSaved(`doc:${id}`);
                else markPending(`doc:${id}`);
              }}
              unsavedRef={unsavedRef}
              flushRef={flushRef}
              filesRef={filesRef}
              editRef={editRef}
              onBlockHistory={trashed ? undefined : (b) => void openBlockHistory(b)}
              conflicts={conflictBlocks}
              onConflict={conflicts.open}
              ownChoices={ownBlocks}
            />
          )}
        </Suspense>
        {blockHistory && (
          <BlockHistory
            api={api}
            documentId={id}
            blockId={blockHistory}
            readOnly={trashed}
            onRestore={restoreBlock}
            onClose={() => setBlockHistory(null)}
          />
        )}
        {conflicts.dialog}
        {question.dialog}
        {replaced}
      </Pane>
      {!side && !hideSidebar && (
        <ContextSidebar api={api} doc={meta} refreshKey={refreshKey} onOpen={onOpen} onOpenSide={onOpenSide} onOpenWindow={onOpenWindow} onOpenPerson={onOpenPerson} onOpenGraph={onOpenGraph} onError={onError}
          onEditBlock={trashed || points || isCanvas ? undefined : editBlock}
        />
      )}
    </div>
  );
}
