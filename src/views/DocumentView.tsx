import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState, useSyncExternalStore } from 'react';
import type { BlockJson, WeileApi, DocumentData, DocumentKind, DocumentMeta, HistoryPoint } from '../api/types';
import { AnchorTimePicker } from '../components/AnchorTimePicker';
import { BlockHistory } from '../components/BlockHistory';
import { ContextSidebar } from '../components/ContextSidebar';
import type { EditBlock } from '../editor/Editor';
import { HistoryBar } from '../components/HistoryBar';
import { BackIcon, ClockIcon, CloseIcon, NewWindowIcon } from '../components/icons';
import { Menu } from '../components/Menu';
import { SaveButton } from '../components/SaveButton';
import { hasFiles } from '../lib/attachments';
import { docLinkStore } from '../editor/docLinkStore';
import { changedBlockIds, contentKey, withRemovedBlocks } from '../lib/blocks';
import { formatLong, localTimeZone } from '../lib/time';
import { t } from '../i18n';
import { isPending, keepLost, markFailed, markPending, markSaved, registerFlusher, registerUnsaved, subscribeSaveState, trackSave, whenSaved } from '../lib/pendingSaves';

// BlockNote ist groß und braucht ein echtes DOM: getrennt laden (auch für Tests austauschbar).
const Editor = lazy(() => import('../editor/Editor').then((m) => ({ default: m.Editor })));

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
  onError: (message: string) => void;
  /** Dokument aus der Kontext-Seitenleiste neben diesem öffnen. */
  onOpenSide?: (id: string) => void;
  /** Diese Notiz in einem eigenen Fenster öffnen (nur Desktop). */
  onOpenWindow?: (id: string) => void;
  /** „Zurück“ in der Werkzeugleiste (vorige Ansicht). */
  onBack?: () => void;
  /** „Schließen“ in der Werkzeugleiste (Hauptfenster: zur Timeline; Notizfenster: Fenster zu). */
  onClose?: () => void;
  /** Symbol „In neuem Fenster öffnen“ im Kopf zeigen (nicht, wenn die Notiz schon ein eigenes Fenster ist). */
  windowButton?: boolean;
  /** Ohne Kontext-Seitenleiste (Hauptdokument, während daneben ein zweites offen ist). */
  hideSidebar?: boolean;
  /** Zweites Dokument daneben: eigene Kopfzeile statt „Löschen“, keine Seitenleiste. */
  side?: { onClose: () => void; onSwap: () => void; onPromote: () => void };
  /** Meldet die Art des Dokuments (Notiz/Thema), sobald sie bekannt ist oder sich ändert. */
  onKind?: (kind: DocumentKind) => void;
  /** Großen Graphen öffnen (Knoten hervorgehoben). */
  onOpenGraph?: (focus: string) => void;
}

interface PastState {
  at: number;
  blocks: BlockJson[];
  changed: string[];
  /** In diesem Schritt entfernte Blöcke; stehen durchgestrichen an ihrer alten Stelle in `blocks`. */
  removed: string[];
}

const notFound = (e: unknown) => /Nicht gefunden: Dokument|Not found: Document/.test(String(e));

/** Hat sich gegenüber dem bekannten Stand etwas geändert, das diese Ansicht überschreiben würde? */
const differs = (known: { title: string; content: string; trashed: boolean }, d: DocumentData) =>
  d.title !== known.title || (d.deletedAt !== null) !== known.trashed || contentKey(d.blocks) !== known.content;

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
export function DocumentView({ api, id, now, theme, autoFocus, focusBlock, onOpen, onOpenPerson, onTrashed, onError, onOpenSide, onOpenWindow, windowButton = true, onBack, onClose, hideSidebar, side, onKind, onOpenGraph }: Props) {
  const titleId = useId();
  const [doc, setDoc] = useState<DocumentData | null>(null);
  // Endgültig gelöscht (z. B. per „Zurück“ erreicht): eigener Hinweis statt Ladefehler.
  const [missing, setMissing] = useState(false);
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

  // Was von dieser Notiz zuletzt gelesen oder von hier gespeichert wurde. Weicht die Bibliothek davon ab,
  // hat ein anderes Gerät sie geändert.
  const known = useRef<{ title: string; content: string; trashed: boolean } | null>(null);
  const learn = useCallback((d: DocumentData) => {
    known.current = { title: d.title, content: contentKey(d.blocks), trashed: d.deletedAt !== null };
  }, []);
  const [foreign, setForeign] = useState(false);
  const unsavedRef = useRef<(() => string | null) | null>(null);
  const titleRef = useRef('');
  titleRef.current = title;

  useEffect(() => {
    let alive = true;
    setDoc(null);
    setMissing(false);
    setForeign(false);
    known.current = null;
    // Vor dem Laden anmelden: Solange der Editor offen ist, ändern KI-Agenten das Dokument nicht
    // (sonst überschriebe der Editor ihre Änderung beim nächsten Speichern).
    const opened = api.documentOpened(id).catch(() => {});
    opened
      .then(() => api.getDocument(id, { forEditor: true }))
      .then((d) => {
        if (!alive) return;
        learn(d);
        setDoc(d);
        setMeta(d);
        setTitle(d.title);
      })
      .catch((e) => {
        if (!alive) return;
        if (notFound(e)) setMissing(true);
        else onError(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
      });
    return () => {
      alive = false;
      // Erst abmelden, wenn das Speichern beim Schließen des Editors durch ist.
      void opened
        .then(whenSaved)
        .then(() => api.documentClosed(id))
        .catch(() => {});
    };
  }, [api, id, onError, learn]);

  const gone = useRef(false);
  const flushTitle = useCallback((): Promise<void> => {
    if (titleTimer.current) clearTimeout(titleTimer.current);
    titleTimer.current = null;
    const next = pendingTitle.current;
    pendingTitle.current = null;
    if (next === null) return Promise.resolve();
    return trackSave(api.setTitle(id, next))
      .then((m) => {
        docLinkStore.remember([m]);
        setMeta(m);
        if (known.current) known.current = { ...known.current, title: m.title };
        if (pendingTitle.current === null) markSaved(`title:${id}`);
      })
      .catch((e) => {
        // Bleibt offen, bis es gelingt; ist die Ansicht schon zu, steht er nur noch hier.
        if (gone.current) keepLost({ title: next, text: '' });
        else pendingTitle.current ??= next;
        markFailed(`title:${id}`);
        onError(t('Titel nicht gespeichert: {e}', { e: String(e) }));
      });
  }, [api, id, onError]);

  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
      void flushTitle();
    };
  }, [flushTitle]);
  useEffect(() => registerFlusher(flushTitle), [flushTitle]);
  useEffect(
    () =>
      registerUnsaved(() => {
        const text = unsavedRef.current?.() ?? null;
        return text === null && pendingTitle.current === null ? null : { title: titleRef.current, text: text ?? '' };
      }),
    [],
  );

  // Eingespieltes vom anderen Gerät. Das Ereignis nennt auch Unverändertes und kommt auch nach eigenem
  // Speichern (Notizfenster), deshalb zählt nur der Vergleich.
  useEffect(() => {
    let alive = true;
    let looking = false;
    let again = false;
    const look = async () => {
      if (looking) return void (again = true);
      looking = true;
      do {
        again = false;
        await whenSaved();
        const before = known.current;
        if (!before) break; // lädt noch
        const now = await api.getDocument(id).catch((e) => (notFound(e) ? null : undefined));
        if (!alive || now === undefined) break;
        // Inzwischen von hier gespeichert: noch einmal.
        if (known.current !== before) again = true;
        else if (now === null || differs(before, now)) setForeign(true);
        else setMeta(now);
      } while (again && alive);
      looking = false;
    };
    const off = api.onDocumentsChanged((changed) => {
      if (!changed || changed === id) void look();
    });
    return () => {
      alive = false;
      off();
    };
  }, [api, id]);
  const pendingHere = useSyncExternalStore(subscribeSaveState, () => isPending(`doc:${id}`, `title:${id}`));

  const refreshTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const refreshAfterSave = useCallback(() => {
    if (refreshTimer.current) clearTimeout(refreshTimer.current);
    refreshTimer.current = null;
    api.getDocument(id).then(setMeta, () => {});
    setRefreshKey((k) => k + 1);
  }, [api, id]);
  const onSaved = useCallback(
    (deferred?: boolean) => {
      if (!deferred) return refreshAfterSave();
      if (refreshTimer.current) clearTimeout(refreshTimer.current);
      refreshTimer.current = setTimeout(refreshAfterSave, CONTEXT_REFRESH_DELAY_MS);
    },
    [refreshAfterSave],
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

  const toggleHistory = async () => {
    if (points) {
      setPoints(null);
      return;
    }
    try {
      await flushRef.current?.();
      setDoc(await api.getDocument(id, { forEditor: true }));
      const p = await api.history(id);
      setPoints(p);
      setIndex(Math.max(0, p.length - 1));
    } catch (e) {
      onError(t('Historie konnte nicht geladen werden: {e}', { e: String(e) }));
    }
  };

  // Vor dem Wechsel vom bearbeitbaren Stand in die Vergangenheit: speichern und neu laden,
  // damit der Editor beim Zurückkehren den aktuellen Stand zeigt.
  const changeIndex = async (i: number) => {
    if (points && index === points.length - 1 && i < index) {
      try {
        await flushRef.current?.();
        const d = await api.getDocument(id, { forEditor: true });
        learn(d); // so zeigt ihn der Editor beim Zurückkehren
        setDoc(d);
        setPoints(await api.history(id));
      } catch (e) {
        onError(t('Historie konnte nicht geladen werden: {e}', { e: String(e) }));
        return;
      }
    }
    setIndex(i);
  };

  const restore = async () => {
    if (!past || !points || points[index]?.at !== past.at) return; // Stand noch nicht geladen
    if (meta.deletedAt !== null) return; // im Papierkorb schreibgeschützt
    setRestoring(true);
    try {
      await api.restoreVersion(id, past.at);
      const d = await api.getDocument(id, { forEditor: true });
      learn(d);
      setDoc(d);
      setMeta(d);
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
      flushTitle();
      onTrashed(await api.trash(id));
    } catch (e) {
      onError(t('Verschieben in den Papierkorb fehlgeschlagen: {e}', { e: String(e) }));
    }
  };

  const restoreFromTrash = () =>
    api.restore(id).then(
      (m) => {
        if (known.current) known.current = { ...known.current, trashed: false };
        setMeta(m);
        setRefreshKey((k) => k + 1);
      },
      (e) => onError(t('Wiederherstellen fehlgeschlagen: {e}', { e: String(e) })),
    );

  /** Den Stand vom anderen Gerät zeigen; nur, solange hier nichts Ungespeichertes steht. */
  const reloadForeign = async () => {
    try {
      const d = await api.getDocument(id, { forEditor: true });
      if (isPending(`doc:${id}`, `title:${id}`)) return;
      learn(d);
      setDoc(d);
      setMeta(d);
      setTitle(d.title);
      setPoints(null);
      setPast(null);
      setForeign(false);
      setEditorKey((k) => k + 1);
      setRefreshKey((k) => k + 1);
    } catch (e) {
      if (notFound(e)) setMissing(true);
      else onError(t('Dokument konnte nicht geladen werden: {e}', { e: String(e) }));
    }
  };

  const openBlockHistory = async (blockId: string) => {
    await flushRef.current?.(); // die letzte Fassung soll dem Editor entsprechen
    setBlockHistory(blockId);
  };

  // Fehler wirft BlockHistory selbst an, damit er im Dialog steht.
  const restoreBlock = async (versionId: number) => {
    const blockId = blockHistory;
    await flushRef.current?.();
    await api.restoreBlock(id, versionId);
    const d = await api.getDocument(id, { forEditor: true });
    learn(d);
    setDoc(d);
    setMeta(d);
    setBlockHistory(null);
    setJumpTo(blockId ?? undefined);
    setEditorKey((k) => k + 1);
    setRefreshKey((k) => k + 1);
  };

  const trashed = meta.deletedAt !== null;
  const otherZone = meta.anchorTz !== localTimeZone();
  // Nur anzeigen, solange der geladene Stand zum Reglerpunkt passt (kein veralteter Stand nach Schließen/Wiederherstellen).
  const shown = past && points && index < points.length - 1 && points[index].at === past.at ? past : null;

  return (
    <div className={side ? 'wl-docwrap wl-docwrap--side' : 'wl-docwrap'}>
      <Pane
        className="wl-doc"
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
          <span className="wl-spacer" />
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
          {onOpenWindow && windowButton && !side && (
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
                ...(onOpenWindow && windowButton ? [{ label: t('In neuem Fenster öffnen'), run: () => onOpenWindow(id) }] : []),
                meta.kind === 'topic'
                  ? { label: t('In Notiz umwandeln (mit Zeitpunkt)'), run: () => changeKind('note') }
                  : { label: t('In Thema umwandeln (ohne Zeitpunkt)'), run: () => changeKind('topic') },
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
                {t('Allein öffnen')}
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
        {foreign && (
          <div className="wl-notice wl-doc__foreign" role="status">
            <span>{t('Auf einem anderen Gerät geändert. Schließe die Notiz und öffne sie neu, bevor du weiterschreibst.')}</span>
            {!pendingHere && (
              <button type="button" className="wl-btn wl-btn--small" onClick={() => void reloadForeign()}>
                {t('Neu laden')}
              </button>
            )}
          </div>
        )}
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
        <input
          id={titleId}
          className="wl-title"
          placeholder={meta.kind === 'topic' ? t('Name des Themas') : t('Titel (optional)')}
          value={title}
          readOnly={trashed}
          onChange={(e) => {
            setTitle(e.target.value);
            pendingTitle.current = e.target.value;
            markPending(`title:${id}`);
            if (titleTimer.current) clearTimeout(titleTimer.current);
            titleTimer.current = setTimeout(flushTitle, TITLE_SAVE_DELAY_MS);
          }}
          onBlur={flushTitle}
        />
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
            <Editor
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
            <Editor
              key={`live-${editorKey}-${trashed}`}
              editable={!trashed}
              api={api}
              documentId={id}
              anchorAt={meta.anchorAt}
              initialBlocks={doc.blocks}
              theme={theme}
              autoFocus={autoFocus && editorKey === 0}
              focusBlockId={editorKey === 0 ? focusBlock : jumpTo}
              onSaved={onSaved}
              onError={onError}
              onStored={(blocks) => {
                if (known.current) known.current = { ...known.current, content: contentKey(blocks) };
              }}
              onLost={(text) => keepLost({ title: titleRef.current, text })}
              unsavedRef={unsavedRef}
              flushRef={flushRef}
              filesRef={filesRef}
              editRef={editRef}
              onBlockHistory={trashed ? undefined : (b) => void openBlockHistory(b)}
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
      </Pane>
      {!side && !hideSidebar && (
        <ContextSidebar api={api} doc={meta} refreshKey={refreshKey} onOpen={onOpen} onOpenSide={onOpenSide} onOpenWindow={onOpenWindow} onOpenPerson={onOpenPerson} onOpenGraph={onOpenGraph} onError={onError}
          onEditBlock={trashed || points ? undefined : editBlock}
        />
      )}
    </div>
  );
}
