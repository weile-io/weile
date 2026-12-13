import { lazy, Suspense, useCallback, useEffect, useId, useRef, useState } from 'react';
import type { BlockJson, ContextApi, DocumentData, DocumentMeta, HistoryPoint } from '../api/types';
import { AnchorTimePicker } from '../components/AnchorTimePicker';
import { BlockHistory } from '../components/BlockHistory';
import { ContextSidebar } from '../components/ContextSidebar';
import { HistoryBar } from '../components/HistoryBar';
import { BackIcon, ClockIcon, CloseIcon, NewWindowIcon } from '../components/icons';
import { Menu } from '../components/Menu';
import { SaveButton } from '../components/SaveButton';
import { hasFiles } from '../lib/attachments';
import { docLinkStore } from '../editor/docLinkStore';
import { changedBlockIds, withRemovedBlocks } from '../lib/blocks';
import { formatLong, localTimeZone } from '../lib/time';
import { markFailed, markPending, markSaved, registerFlusher, trackSave } from '../lib/pendingSaves';

// BlockNote ist groß und braucht ein echtes DOM: getrennt laden (auch für Tests austauschbar).
const Editor = lazy(() => import('../editor/Editor').then((m) => ({ default: m.Editor })));

export const TITLE_SAVE_DELAY_MS = 500;

interface Props {
  api: ContextApi;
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
}

interface PastState {
  at: number;
  blocks: BlockJson[];
  changed: string[];
  /** In diesem Schritt entfernte Blöcke; stehen durchgestrichen an ihrer alten Stelle in `blocks`. */
  removed: string[];
}

/** Dokumentansicht: Zeitstempel, Titel, Tags, Editor bzw. Historie, Kontext-Seitenleiste. */
export function DocumentView({ api, id, now, theme, autoFocus, focusBlock, onOpen, onOpenPerson, onTrashed, onError, onOpenSide, onOpenWindow, windowButton = true, onBack, onClose, hideSidebar, side }: Props) {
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

  useEffect(() => {
    let alive = true;
    setDoc(null);
    setMissing(false);
    api
      .getDocument(id)
      .then((d) => {
        if (!alive) return;
        setDoc(d);
        setMeta(d);
        setTitle(d.title);
      })
      .catch((e) => {
        if (!alive) return;
        if (/Nicht gefunden: Dokument/.test(String(e))) setMissing(true);
        else onError(`Dokument konnte nicht geladen werden: ${String(e)}`);
      });
    return () => {
      alive = false;
    };
  }, [api, id, onError]);

  const flushTitle = useCallback((): Promise<void> => {
    if (titleTimer.current) clearTimeout(titleTimer.current);
    titleTimer.current = null;
    const t = pendingTitle.current;
    pendingTitle.current = null;
    if (t === null) return Promise.resolve();
    return trackSave(api.setTitle(id, t))
      .then((m) => {
        docLinkStore.remember([m]);
        setMeta(m);
        if (pendingTitle.current === null) markSaved(`title:${id}`);
      })
      .catch((e) => {
        markFailed(`title:${id}`);
        onError(`Titel nicht gespeichert: ${String(e)}`);
      });
  }, [api, id, onError]);

  useEffect(
    () => () => {
      void flushTitle();
    },
    [flushTitle],
  );
  useEffect(() => registerFlusher(flushTitle), [flushTitle]);

  const onSaved = useCallback(() => {
    api.getDocument(id).then(setMeta, () => {});
    setRefreshKey((k) => k + 1);
  }, [api, id]);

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
      .catch((e) => onError(`Stand konnte nicht geladen werden: ${String(e)}`));
    return () => {
      alive = false;
    };
  }, [api, id, points, index, onError]);

  const Pane = side ? 'section' : 'main';
  const paneLabel = side ? 'Zweites Dokument' : undefined;
  if (missing)
    return (
      <div className={side ? 'ctx-docwrap ctx-docwrap--side' : 'ctx-docwrap'}>
        <Pane className="ctx-doc" aria-label={paneLabel}>
          <div className="ctx-doc__toolbar" role="toolbar" aria-label="Notiz">
            {onBack && !side && (
              <button type="button" className="ctx-btn ctx-btn--quiet ctx-tool" title="Zurück zur vorigen Ansicht (Strg/⌘ + [)" onClick={onBack}>
                <BackIcon />
                <span>Zurück</span>
              </button>
            )}
            <span className="ctx-spacer" />
            {(side?.onClose ?? onClose) && (
              <button type="button" className="ctx-btn ctx-btn--quiet ctx-tool" title="Schließen" onClick={side?.onClose ?? onClose}>
                <CloseIcon />
                <span>Schließen</span>
              </button>
            )}
          </div>
          <div className="ctx-notice" role="status">
            <span>Dieses Dokument wurde endgültig gelöscht und lässt sich nicht mehr öffnen.</span>
          </div>
        </Pane>
      </div>
    );
  if (!doc || !meta)
    return (
      <div className={side ? 'ctx-docwrap ctx-docwrap--side' : 'ctx-docwrap'}>
        <Pane className="ctx-doc" aria-label={paneLabel} aria-busy="true" />
      </div>
    );

  const applyAnchor = (ms: number) => {
    setPicking(false);
    api
      .setAnchor(id, ms, localTimeZone())
      .then((m) => {
        docLinkStore.remember([m]);
        setMeta(m);
      })
      .catch((e) => onError(`Ankerzeit nicht gespeichert: ${String(e)}`));
  };

  const toggleHistory = async () => {
    if (points) {
      setPoints(null);
      return;
    }
    try {
      await flushRef.current?.();
      setDoc(await api.getDocument(id));
      const p = await api.history(id);
      setPoints(p);
      setIndex(Math.max(0, p.length - 1));
    } catch (e) {
      onError(`Historie konnte nicht geladen werden: ${String(e)}`);
    }
  };

  // Vor dem Wechsel vom bearbeitbaren Stand in die Vergangenheit: speichern und neu laden,
  // damit der Editor beim Zurückkehren den aktuellen Stand zeigt.
  const changeIndex = async (i: number) => {
    if (points && index === points.length - 1 && i < index) {
      try {
        await flushRef.current?.();
        setDoc(await api.getDocument(id));
        setPoints(await api.history(id));
      } catch (e) {
        onError(`Historie konnte nicht geladen werden: ${String(e)}`);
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
      const d = await api.getDocument(id);
      setDoc(d);
      setMeta(d);
      setPast(null);
      setPoints(null);
      setEditorKey((k) => k + 1);
      setRefreshKey((k) => k + 1);
    } catch (e) {
      onError(`Wiederherstellen fehlgeschlagen: ${String(e)}`);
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
      onError(`Verschieben in den Papierkorb fehlgeschlagen: ${String(e)}`);
    }
  };

  const restoreFromTrash = () =>
    api.restore(id).then(
      (m) => {
        setMeta(m);
        setRefreshKey((k) => k + 1);
      },
      (e) => onError(`Wiederherstellen fehlgeschlagen: ${String(e)}`),
    );

  const openBlockHistory = async (blockId: string) => {
    await flushRef.current?.(); // die letzte Fassung soll dem Editor entsprechen
    setBlockHistory(blockId);
  };

  // Fehler wirft BlockHistory selbst an, damit er im Dialog steht.
  const restoreBlock = async (versionId: number) => {
    const blockId = blockHistory;
    await flushRef.current?.();
    await api.restoreBlock(id, versionId);
    const d = await api.getDocument(id);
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
    <div className={side ? 'ctx-docwrap ctx-docwrap--side' : 'ctx-docwrap'}>
      <Pane
        className="ctx-doc"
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
        <div className="ctx-doc__toolbar" role="toolbar" aria-label="Notiz">
          {onBack && !side && (
            <button type="button" className="ctx-btn ctx-btn--quiet ctx-tool" title="Zurück zur vorigen Ansicht (Strg/⌘ + [)" onClick={onBack}>
              <BackIcon />
              <span>Zurück</span>
            </button>
          )}
          <span className="ctx-spacer" />
          {!trashed && <SaveButton />}
          <button
            type="button"
            className="ctx-btn ctx-btn--quiet ctx-tool"
            aria-pressed={points !== null}
            title="Frühere Stände ansehen und wiederherstellen"
            onClick={() => void toggleHistory()}
          >
            <ClockIcon />
            <span>Historie</span>
          </button>
          {onOpenWindow && windowButton && !side && (
            <button
              type="button"
              className="ctx-btn ctx-btn--quiet ctx-btn--icon"
              title="In neuem Fenster öffnen"
              aria-label="In neuem Fenster öffnen"
              onClick={() => onOpenWindow(id)}
            >
              <NewWindowIcon />
            </button>
          )}
          {!trashed && !side && (
            <Menu
              label="Weitere Aktionen für dieses Dokument"
              items={[
                ...(onOpenWindow && windowButton ? [{ label: 'In neuem Fenster öffnen', run: () => onOpenWindow(id) }] : []),
                { label: 'In den Papierkorb', danger: true, run: () => void moveToTrash() },
              ]}
            />
          )}
          {side && (
            <span className="ctx-doc__pane">
              <button type="button" className="ctx-btn ctx-btn--quiet" title="Seiten tauschen" aria-label="Seiten tauschen" onClick={side.onSwap}>
                ⇄
              </button>
              <button type="button" className="ctx-btn ctx-btn--quiet" title="Allein öffnen (mit Kontext)" onClick={side.onPromote}>
                Allein öffnen
              </button>
              <button type="button" className="ctx-btn ctx-btn--quiet ctx-btn--icon" aria-label="Zweites Dokument schließen" title="Schließen" onClick={side.onClose}>
                <CloseIcon />
              </button>
            </span>
          )}
          {onClose && !side && (
            <button type="button" className="ctx-btn ctx-btn--quiet ctx-tool" title="Notiz schließen" onClick={onClose}>
              <CloseIcon />
              <span>Schließen</span>
            </button>
          )}
        </div>
        <div className="ctx-doc__head">
          <button
            type="button"
            className="ctx-anchor"
            aria-expanded={picking}
            title="Ankerzeit ändern"
            onClick={() => setPicking((p) => !p)}
          >
            {formatLong(meta.anchorAt)}
            {otherZone && <span className="ctx-anchor__tz"> ({meta.anchorTz})</span>}
          </button>
        </div>
        {trashed && (
          <div className="ctx-notice" role="status">
            <span>Dieses Dokument liegt im Papierkorb und ist schreibgeschützt.</span>
            <button type="button" className="ctx-btn" onClick={() => void restoreFromTrash()}>
              Wiederherstellen
            </button>
          </div>
        )}
        {picking && (
          <AnchorTimePicker value={meta.anchorAt} now={now} onApply={applyAnchor} onCancel={() => setPicking(false)} />
        )}
        <label htmlFor={titleId} className="ctx-visually-hidden">
          Titel
        </label>
        <input
          id={titleId}
          className="ctx-title"
          placeholder="Titel (optional)"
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
          <div className="ctx-doc__tags">
            {meta.tags.map((t) => (
              <span key={t} className="ctx-tag">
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
        <Suspense fallback={<div className="ctx-hint">Editor wird geladen …</div>}>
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
              flushRef={flushRef}
              filesRef={filesRef}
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
        <ContextSidebar api={api} doc={meta} refreshKey={refreshKey} onOpen={onOpen} onOpenSide={onOpenSide} onOpenWindow={onOpenWindow} onOpenPerson={onOpenPerson} onError={onError} />
      )}
    </div>
  );
}
