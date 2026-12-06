import { lazy, Suspense, useCallback, useEffect, useRef, useState } from 'react';
import type { ContextApi, DocumentData, DocumentMeta } from '../api/types';
import { AnchorTimePicker } from '../components/AnchorTimePicker';
import { docLinkStore } from '../editor/docLinkStore';
import { formatLong, localTimeZone } from '../lib/time';

// BlockNote ist groß und braucht ein echtes DOM: getrennt laden (auch für Tests austauschbar).
const Editor = lazy(() => import('../editor/Editor').then((m) => ({ default: m.Editor })));

export const TITLE_SAVE_DELAY_MS = 500;

interface Props {
  api: ContextApi;
  id: string;
  now: () => number;
  theme: 'light' | 'dark';
  autoFocus?: boolean;
  onError: (message: string) => void;
}

/** Dokumentansicht: großer Zeitstempel, optionaler Titel, Tags, Editor. */
export function DocumentView({ api, id, now, theme, autoFocus, onError }: Props) {
  const [doc, setDoc] = useState<DocumentData | null>(null);
  const [meta, setMeta] = useState<DocumentMeta | null>(null);
  const [title, setTitle] = useState('');
  const [picking, setPicking] = useState(false);
  const titleTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const pendingTitle = useRef<string | null>(null);

  useEffect(() => {
    let alive = true;
    setDoc(null);
    api
      .getDocument(id)
      .then((d) => {
        if (!alive) return;
        setDoc(d);
        setMeta(d);
        setTitle(d.title);
      })
      .catch((e) => onError(`Dokument konnte nicht geladen werden: ${String(e)}`));
    return () => {
      alive = false;
    };
  }, [api, id, onError]);

  const flushTitle = useCallback(() => {
    if (titleTimer.current) clearTimeout(titleTimer.current);
    titleTimer.current = null;
    const t = pendingTitle.current;
    pendingTitle.current = null;
    if (t === null) return;
    api
      .setTitle(id, t)
      .then((m) => {
        docLinkStore.remember([m]);
        setMeta(m);
      })
      .catch((e) => onError(`Titel nicht gespeichert: ${String(e)}`));
  }, [api, id, onError]);

  useEffect(() => flushTitle, [flushTitle]);

  const refreshMeta = useCallback(() => {
    api.getDocument(id).then(setMeta, () => {});
  }, [api, id]);

  if (!doc || !meta) return <main className="ctx-doc" aria-busy="true" />;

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

  const otherZone = meta.anchorTz !== localTimeZone();

  return (
    <main className="ctx-doc">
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
      {picking && (
        <AnchorTimePicker value={meta.anchorAt} now={now} onApply={applyAnchor} onCancel={() => setPicking(false)} />
      )}
      <label htmlFor="ctx-title" className="ctx-visually-hidden">
        Titel
      </label>
      <input
        id="ctx-title"
        className="ctx-title"
        placeholder="Titel (optional)"
        value={title}
        onChange={(e) => {
          setTitle(e.target.value);
          pendingTitle.current = e.target.value;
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
      <Suspense fallback={<div className="ctx-hint">Editor wird geladen …</div>}>
        <Editor
          api={api}
          documentId={id}
          anchorAt={meta.anchorAt}
          initialBlocks={doc.blocks}
          theme={theme}
          autoFocus={autoFocus}
          onSaved={refreshMeta}
          onError={onError}
        />
      </Suspense>
    </main>
  );
}
